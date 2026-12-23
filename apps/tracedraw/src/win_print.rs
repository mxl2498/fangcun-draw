//! Printing on Windows straight through the spooler and GDI, in this
//! process (#5469). The sheets used to go through a PowerShell script
//! written to the temporary folder that compiled code of its own on the
//! fly; some antivirus programs take that for malware, put the script in
//! quarantine and nothing printed. The scripts stay only as a way out
//! when a printer cannot be reached this way.

use crate::print_layout::{dib_rows, paper_for, pixels_per_mm, strip_place, visible_part};
use crate::printers::{PrintProgress, TileFile};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Graphics::Gdi::{
    CreateDCW, DeleteDC, GetDeviceCaps, ResetDCW, SetBrushOrgEx, SetStretchBltMode, StretchDIBits,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, COLORONCOLOR, DEVMODEW, DIB_RGB_COLORS, DMCOLLATE_TRUE,
    DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DM_COLLATE, DM_COPIES, DM_IN_BUFFER, DM_IN_PROMPT,
    DMPAPER_USER, DM_ORIENTATION, DM_OUT_BUFFER, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH,
    HALFTONE, HDC, SRCCOPY,
};
use windows_sys::Win32::Graphics::Printing::{
    ClosePrinter, DocumentPropertiesW, EndDocPrinter, EndPagePrinter, GetPrinterDriverW,
    GetPrinterW, OpenPrinterW, StartDocPrinterW, StartPagePrinter, WritePrinter, DOC_INFO_1W,
    DRIVER_INFO_2W, PRINTER_INFO_5W,
};
use windows_sys::Win32::Storage::Xps::{
    AbortDoc, DeviceCapabilitiesW, EndDoc, EndPage, StartDocW, StartPage, DC_PAPERS, DC_PAPERSIZE,
    DOCINFOW,
};

/// How a print that did not go ended.
pub enum PrintError {
    /// Nothing reached the printer's queue: another way may be tried.
    NotSent(String),
    /// Part of the job may have gone.
    Failed(String),
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn last_error() -> u32 {
    unsafe { windows_sys::Win32::Foundation::GetLastError() }
}

/// An open printer, closed when dropped.
struct Printer(HANDLE);

impl Printer {
    fn open(name: &[u16]) -> Result<Printer, String> {
        let mut h: HANDLE = 0;
        if unsafe { OpenPrinterW(name.as_ptr(), &mut h, std::ptr::null()) } == 0 || h == 0 {
            return Err(format!("OpenPrinter: error {}", last_error()));
        }
        Ok(Printer(h))
    }
}

impl Drop for Printer {
    fn drop(&mut self) {
        unsafe { ClosePrinter(self.0) };
    }
}

/// Whether the driver of `printer` is a PostScript one (its file is the
/// system's PostScript driver), read from the spooler.
fn is_postscript(p: &Printer) -> Result<bool, String> {
    let mut needed = 0u32;
    unsafe { GetPrinterDriverW(p.0, std::ptr::null(), 2, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return Err(format!("GetPrinterDriver: error {}", last_error()));
    }
    // u64s keep the buffer aligned for the structure at its start.
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let ok = unsafe {
        GetPrinterDriverW(p.0, std::ptr::null(), 2, buf.as_mut_ptr().cast(), needed, &mut needed)
    };
    if ok == 0 {
        return Err(format!("GetPrinterDriver: error {}", last_error()));
    }
    let info = unsafe { &*(buf.as_ptr() as *const DRIVER_INFO_2W) };
    let path = unsafe { from_wide_ptr(info.pDriverPath) };
    Ok(path.to_ascii_uppercase().contains("PSCRIPT"))
}

unsafe fn from_wide_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
}

/// Send `data` as it is (the spooler's RAW data type) to `printer` under
/// `title`, when its driver is a PostScript one (#4052). `Ok(false)` when
/// it is not (nothing sent).
pub fn send_postscript(printer: &str, data: &[u8], title: &str) -> Result<bool, PrintError> {
    let name = wide(printer);
    let p = Printer::open(&name).map_err(PrintError::NotSent)?;
    if !is_postscript(&p).map_err(PrintError::NotSent)? {
        return Ok(false);
    }
    let mut doc_name = wide(title);
    let mut raw = wide("RAW");
    let info = DOC_INFO_1W {
        pDocName: doc_name.as_mut_ptr(),
        pOutputFile: std::ptr::null_mut(),
        pDatatype: raw.as_mut_ptr(),
    };
    if unsafe { StartDocPrinterW(p.0, 1, &info) } == 0 {
        return Err(PrintError::NotSent(format!("StartDocPrinter: error {}", last_error())));
    }
    let mut written = 0u32;
    let ok = unsafe {
        StartPagePrinter(p.0);
        let ok = WritePrinter(p.0, data.as_ptr().cast(), data.len() as u32, &mut written);
        EndPagePrinter(p.0);
        EndDocPrinter(p.0);
        ok
    };
    if ok == 0 || written as usize != data.len() {
        return Err(PrintError::Failed(format!("WritePrinter: error {}", last_error())));
    }
    log::info!("PostScript print on {printer}: sent {written} bytes");
    Ok(true)
}

/// The printer's settings (DEVMODE) with its driver's private part, in a
/// buffer aligned for the structure.
#[derive(Clone)]
struct DevMode(Vec<u64>);

/// The settings chosen with Properties in the Print dialog, per printer,
/// for the prints of this session only (#5892: Properties opened the
/// printer's own preferences, the defaults of every program, and what was
/// set there for one drawing stayed for everything printed afterwards).
static JOB_SETTINGS: std::sync::Mutex<Vec<(String, DevMode)>> = std::sync::Mutex::new(Vec::new());

fn job_settings(printer: &str) -> Option<DevMode> {
    let kept = JOB_SETTINGS.lock().ok()?;
    kept.iter()
        .find(|(n, _)| n == printer)
        .map(|(_, d)| d.clone())
}

/// Show the driver's settings for `printer` as the settings of the next
/// prints of this drawing session, starting from what was chosen before,
/// over the window `owner`. Windows' own defaults for the printer are left
/// as they are. Ok(true) when the settings were taken, Ok(false) when the
/// window was cancelled.
pub fn edit_job_settings(printer: &str, owner: isize) -> Result<bool, String> {
    let name = wide(printer);
    let p = Printer::open(&name)?;
    let start = match job_settings(printer) {
        Some(d) => d,
        None => DevMode::of(&p, &name)?,
    };
    // Room for the driver's whole structure, whatever size it gives now.
    let size = unsafe {
        DocumentPropertiesW(0, p.0, name.as_ptr(), std::ptr::null_mut(), std::ptr::null(), 0)
    };
    if size <= 0 {
        return Err(format!("DocumentProperties: error {}", last_error()));
    }
    let mut out = DevMode(vec![0u64; (size as usize).div_ceil(8).max(start.0.len())]);
    let answer = unsafe {
        DocumentPropertiesW(
            owner,
            p.0,
            name.as_ptr(),
            out.0.as_mut_ptr().cast(),
            start.ptr(),
            DM_IN_BUFFER | DM_IN_PROMPT | DM_OUT_BUFFER,
        )
    };
    // IDOK is 1, IDCANCEL 2; below 0 the driver failed.
    if answer < 0 {
        return Err(format!("DocumentProperties: error {}", last_error()));
    }
    if answer != 1 {
        return Ok(false);
    }
    // The paper chosen there becomes the dialog's sheet (#5812).
    if let Some(paper) = out.paper(&p, &name, printer) {
        crate::printers::set_chosen_paper(paper);
    }
    if let Ok(mut kept) = JOB_SETTINGS.lock() {
        kept.retain(|(n, _)| n != printer);
        kept.push((printer.to_string(), out));
    }
    Ok(true)
}

impl DevMode {
    /// The settings a print on the printer starts from: those chosen with
    /// Properties this session, else the printer's defaults.
    fn for_job(p: &Printer, name: &[u16], printer: &str) -> Result<DevMode, String> {
        match job_settings(printer) {
            Some(mut d) => {
                d.merge(p, name);
                Ok(d)
            }
            None => DevMode::of(p, name),
        }
    }

    fn of(p: &Printer, name: &[u16]) -> Result<DevMode, String> {
        let size = unsafe {
            DocumentPropertiesW(0, p.0, name.as_ptr(), std::ptr::null_mut(), std::ptr::null(), 0)
        };
        if size <= 0 {
            return Err(format!("DocumentProperties: error {}", last_error()));
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let got = unsafe {
            DocumentPropertiesW(
                0,
                p.0,
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                std::ptr::null(),
                DM_OUT_BUFFER,
            )
        };
        if got < 0 {
            return Err(format!("DocumentProperties: error {}", last_error()));
        }
        Ok(DevMode(buf))
    }

    /// The paper the settings ask for: its own width and length when the
    /// driver gives them, else the size of the driver's paper they name;
    /// and the orientation.
    fn paper(&mut self, p: &Printer, name: &[u16], printer: &str) -> Option<crate::printers::ChosenPaper> {
        let (fields, id, length, width, orientation) = {
            let d = self.get();
            let a = unsafe { d.Anonymous1.Anonymous1 };
            (d.dmFields, a.dmPaperSize, a.dmPaperLength, a.dmPaperWidth, a.dmOrientation)
        };
        let own = (fields & DM_PAPERWIDTH != 0 && fields & DM_PAPERLENGTH != 0 && width > 0 && length > 0)
            .then(|| (f64::from(width) / 10.0, f64::from(length) / 10.0));
        let size = own.or_else(|| {
            (fields & DM_PAPERSIZE != 0)
                .then(|| papers(name, &port(p)))?
                .into_iter()
                .find(|&(i, _, _)| i == id)
                .map(|(_, w, h)| (w, h))
        })?;
        let landscape = (fields & DM_ORIENTATION != 0)
            .then_some(orientation == DMORIENT_LANDSCAPE as i16);
        Some(crate::printers::ChosenPaper {
            printer: printer.to_string(),
            size: tracedraw_core::geometry::Size::new(size.0, size.1),
            landscape,
        })
    }

    fn get(&mut self) -> &mut DEVMODEW {
        unsafe { &mut *(self.0.as_mut_ptr() as *mut DEVMODEW) }
    }

    fn ptr(&self) -> *const DEVMODEW {
        self.0.as_ptr() as *const DEVMODEW
    }

    /// Let the driver merge the changes into its private part.
    fn merge(&mut self, p: &Printer, name: &[u16]) {
        let copy = self.0.clone();
        unsafe {
            DocumentPropertiesW(
                0,
                p.0,
                name.as_ptr(),
                self.0.as_mut_ptr().cast(),
                copy.as_ptr().cast(),
                DM_IN_BUFFER | DM_OUT_BUFFER,
            )
        };
    }
}

/// The port the printer is on, as the driver's capabilities ask for it.
fn port(p: &Printer) -> Vec<u16> {
    let mut needed = 0u32;
    unsafe { GetPrinterW(p.0, 5, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return vec![0];
    }
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    if unsafe { GetPrinterW(p.0, 5, buf.as_mut_ptr().cast(), needed, &mut needed) } == 0 {
        return vec![0];
    }
    let info = unsafe { &*(buf.as_ptr() as *const PRINTER_INFO_5W) };
    wide(&unsafe { from_wide_ptr(info.pPortName) })
}

/// The driver's papers: id, width and height in mm, upright.
fn papers(name: &[u16], port: &[u16]) -> Vec<(i16, f64, f64)> {
    unsafe {
        let n = DeviceCapabilitiesW(
            name.as_ptr(),
            port.as_ptr(),
            DC_PAPERS,
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if n <= 0 {
            return Vec::new();
        }
        let n = n as usize;
        let mut ids = vec![0u16; n];
        let mut sizes = vec![[0i32; 2]; n];
        if DeviceCapabilitiesW(
            name.as_ptr(),
            port.as_ptr(),
            DC_PAPERS,
            ids.as_mut_ptr(),
            std::ptr::null(),
        ) <= 0
            || DeviceCapabilitiesW(
                name.as_ptr(),
                port.as_ptr(),
                DC_PAPERSIZE,
                sizes.as_mut_ptr().cast(),
                std::ptr::null(),
            ) <= 0
        {
            return Vec::new();
        }
        ids.iter()
            .zip(&sizes)
            .map(|(&id, s)| (id as i16, s[0] as f64 / 10.0, s[1] as f64 / 10.0))
            .collect()
    }
}

/// A printer device context, deleted when dropped.
struct Dc(HDC);

impl Drop for Dc {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.0) };
    }
}

/// Draw the picture file `path` at `place` (printer pixels) on `hdc`,
/// only its part inside `printable`.
fn draw_strip(
    hdc: HDC,
    path: &std::path::Path,
    place: (i32, i32, i32, i32),
    printable: (i32, i32),
    smooth: bool,
) -> Result<(), String> {
    let img = image::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .into_rgba8();
    let Some((src, (x, y, w, h))) = visible_part(img.width(), img.height(), place, printable)
    else {
        return Ok(());
    };
    let rows = dib_rows(img.as_raw(), img.width(), src);
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: src.2 as i32,
        // Top-down rows.
        biHeight: -(src.3 as i32),
        biPlanes: 1,
        biBitCount: 24,
        biCompression: BI_RGB,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        bmiColors: [unsafe { std::mem::zeroed() }],
    };
    let drawn = unsafe {
        SetStretchBltMode(hdc, if smooth { HALFTONE } else { COLORONCOLOR });
        if smooth {
            SetBrushOrgEx(hdc, 0, 0, std::ptr::null_mut());
        }
        StretchDIBits(
            hdc,
            x,
            y,
            w,
            h,
            0,
            0,
            src.2 as i32,
            src.3 as i32,
            rows.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        )
    };
    if drawn == 0 {
        return Err(format!("StretchDIBits: error {}", last_error()));
    }
    Ok(())
}

/// Print `sheets` (each its width and height in mm and its strips, files
/// drawn at `dpi`) on `printer`: `copies` copies, collated or not, under
/// `title` in the queue, each sheet on the driver's paper of its size
/// when it has one, turned when the sheet is wider than tall. Everything
/// is placed in the printer's own pixels read from the driver (#4647,
/// #4754). `progress` is told of each sheet the queue takes.
#[allow(clippy::too_many_arguments)]
pub fn print_sheets(
    printer: &str,
    sheets: &[(f64, f64, Vec<TileFile>)],
    dpi: f64,
    copies: u32,
    collate: bool,
    title: &str,
    progress: &PrintProgress,
) -> Result<String, PrintError> {
    let name = wide(printer);
    let p = Printer::open(&name).map_err(PrintError::NotSent)?;
    let mut dm = DevMode::for_job(&p, &name, printer).map_err(PrintError::NotSent)?;
    let papers = papers(&name, &port(&p));
    {
        let d = dm.get();
        d.dmFields |= DM_COPIES | DM_COLLATE;
        d.Anonymous1.Anonymous1.dmCopies = copies.clamp(1, 999) as i16;
        d.dmCollate = if collate { DMCOLLATE_TRUE } else { 0 };
    }
    // The printer's own paper, for sheets of no size the driver has.
    let (own_paper, own_fields) = {
        let d = dm.get();
        (unsafe { d.Anonymous1.Anonymous1.dmPaperSize }, d.dmFields & DM_PAPERSIZE)
    };
    // Whether a sheet before asked for a custom paper size, to be undone
    // for a sheet on one of the driver's papers.
    let custom = std::cell::Cell::new(false);
    // Each sheet's paper and orientation, set before its page starts.
    let setup = |dm: &mut DevMode, w: f64, h: f64| -> Option<(f64, f64)> {
        let paper = paper_for(w, h, &papers);
        let d = dm.get();
        if custom.replace(false) {
            d.dmFields &= !(DM_PAPERWIDTH | DM_PAPERLENGTH);
        }
        d.dmFields |= DM_ORIENTATION;
        let landscape = w > h;
        d.Anonymous1.Anonymous1.dmOrientation =
            if landscape { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT } as i16;
        let Some((id, pw, ph)) = paper else {
            // A sheet of no size the driver lists (13 x 19 in on a
            // production printer, #6789): asked for by its width and
            // length, as a custom paper. Left on the driver's own paper,
            // some drivers fitted the sheet to that paper and it came out
            // at half its size. A driver that takes no custom size keeps
            // its paper, and the page is fitted to it as before.
            let (short, long) = (w.min(h), w.max(h));
            let tenths = |mm: f64| (mm * 10.0).round().clamp(1.0, f64::from(i16::MAX)) as i16;
            if short > 0.0 && long.is_finite() {
                d.dmFields |= DM_PAPERSIZE | DM_PAPERWIDTH | DM_PAPERLENGTH;
                d.Anonymous1.Anonymous1.dmPaperSize = DMPAPER_USER as i16;
                d.Anonymous1.Anonymous1.dmPaperWidth = tenths(short);
                d.Anonymous1.Anonymous1.dmPaperLength = tenths(long);
                custom.set(true);
                return Some(if landscape { (long, short) } else { (short, long) });
            }
            d.dmFields = (d.dmFields & !DM_PAPERSIZE) | own_fields;
            d.Anonymous1.Anonymous1.dmPaperSize = own_paper;
            return None;
        };
        d.dmFields |= DM_PAPERSIZE;
        d.Anonymous1.Anonymous1.dmPaperSize = id;
        Some(if landscape { (ph, pw) } else { (pw, ph) })
    };
    let first = sheets.first().map_or((0.0, 0.0), |s| (s.0, s.1));
    let mut paper = setup(&mut dm, first.0, first.1);
    dm.merge(&p, &name);
    let driver = wide("WINSPOOL");
    let hdc = unsafe { CreateDCW(driver.as_ptr(), name.as_ptr(), std::ptr::null(), dm.ptr()) };
    if hdc == 0 {
        return Err(PrintError::NotSent(format!("CreateDC: error {}", last_error())));
    }
    let dc = Dc(hdc);
    let doc_name = wide(title);
    let info = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: doc_name.as_ptr(),
        lpszOutput: std::ptr::null(),
        lpszDatatype: std::ptr::null(),
        fwType: 0,
    };
    if unsafe { StartDocW(dc.0, &info) } <= 0 {
        return Err(PrintError::NotSent(format!("StartDoc: error {}", last_error())));
    }
    progress.start(PrintProgress::SENDING, sheets.len());
    let mut sent = 0usize;
    // Until a sheet has gone the job is given up whole on a failure, and
    // another way may be tried.
    let fail = |sent: usize, e: String| {
        unsafe { AbortDoc(dc.0) };
        if sent == 0 {
            PrintError::NotSent(e)
        } else {
            PrintError::Failed(e)
        }
    };
    for (i, (w, h, tiles)) in sheets.iter().enumerate() {
        if i > 0 {
            paper = setup(&mut dm, *w, *h);
            dm.merge(&p, &name);
            unsafe { ResetDCW(dc.0, dm.ptr()) };
        }
        if unsafe { StartPage(dc.0) } <= 0 {
            return Err(fail(sent, format!("StartPage: error {}", last_error())));
        }
        let cap = |i: i32| unsafe { GetDeviceCaps(dc.0, i) } as f64;
        // LOGPIXELSX/Y, PHYSICALWIDTH/HEIGHT, PHYSICALOFFSETX/Y,
        // HORZRES/VERTRES (the printable area from its corner).
        let (lx, ly) = (cap(88), cap(90));
        let (pw, ph) = (cap(110), cap(111));
        let (ox, oy) = (cap(112), cap(113));
        let printable = (cap(8) as i32, cap(10) as i32);
        let k = pixels_per_mm((lx, ly), (pw, ph), paper.unwrap_or((0.0, 0.0)));
        if i == 0 {
            log::info!(
                "page {pw} x {ph} px at {lx} x {ly} dpi, paper {paper:?} mm, offset {ox} x {oy}, \
                 printable {printable:?}, {:.4} x {:.4} px/mm",
                k.0,
                k.1
            );
        }
        let smooth = !((k.0 * 25.4 - dpi).abs() < 1.0 && (k.1 * 25.4 - dpi).abs() < 1.0);
        for t in tiles {
            let place = strip_place((t.x, t.y, t.width, t.height), k, (ox, oy));
            if let Err(e) = draw_strip(dc.0, &t.path, place, printable, smooth) {
                return Err(fail(sent, e));
            }
        }
        if unsafe { EndPage(dc.0) } <= 0 {
            return Err(fail(sent, format!("EndPage: error {}", last_error())));
        }
        sent += 1;
        progress.set_done(sent);
    }
    if unsafe { EndDoc(dc.0) } <= 0 {
        return Err(PrintError::Failed(format!("EndDoc: error {}", last_error())));
    }
    Ok(format!("sent {sent} sheet(s) at {} dpi to {printer}", dpi.round()))
}
