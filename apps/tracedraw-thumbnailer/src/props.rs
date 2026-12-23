//! The property handler (#5344): Explorer's Tags, Authors, Subject,
//! Comments, Copyright and Rating of a `.tdraw` drawing, read from File >
//! Document Properties by [`super::file_properties`]. Read only: Explorer
//! is told no property can be written.

use std::cell::RefCell;
use std::sync::atomic::Ordering;

use windows::core::{implement, Ref, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, PROPERTYKEY, STG_E_ACCESSDENIED, S_FALSE,
};
use windows::Win32::System::Com::StructuredStorage::{
    InitPropVariantFromStringVector, PROPVARIANT,
};
use windows::Win32::System::Com::{CoTaskMemAlloc, IStream};
use windows::Win32::System::Variant::{VT_LPWSTR, VT_UI4};
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithStream, IInitializeWithStream_Impl, IPropertyStore,
    IPropertyStoreCapabilities, IPropertyStoreCapabilities_Impl, IPropertyStore_Impl,
};

use crate::com::LIVE;
use crate::FileProperties;

/// The summary information properties (System.Title's set).
const SUMMARY: GUID = GUID::from_u128(0xF29F85E0_4FF9_1068_AB91_08002B27B3D9);
/// The media properties set (System.Rating, System.Copyright).
const MEDIA: GUID = GUID::from_u128(0x64440492_4C8B_11D1_8B70_080036B11A03);

const fn key(fmtid: GUID, pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid, pid }
}

/// System.Keywords (Tags), System.Author, System.Subject, System.Comment,
/// System.Copyright, System.Rating.
const KEYWORDS: PROPERTYKEY = key(SUMMARY, 5);
const AUTHOR: PROPERTYKEY = key(SUMMARY, 4);
const SUBJECT: PROPERTYKEY = key(SUMMARY, 3);
const COMMENT: PROPERTYKEY = key(SUMMARY, 6);
const COPYRIGHT: PROPERTYKEY = key(MEDIA, 11);
const RATING: PROPERTYKEY = key(MEDIA, 9);

#[implement(IPropertyStore, IPropertyStoreCapabilities, IInitializeWithStream)]
pub(crate) struct Properties {
    props: RefCell<Option<FileProperties>>,
}

impl Properties {
    pub(crate) fn new() -> Self {
        LIVE.fetch_add(1, Ordering::SeqCst);
        Properties {
            props: RefCell::new(None),
        }
    }

    /// The keys the drawing has a value for, in Explorer's order.
    fn keys(&self) -> Vec<PROPERTYKEY> {
        let p = self.props.borrow();
        let Some(p) = p.as_ref() else {
            return Vec::new();
        };
        [
            (KEYWORDS, !p.keywords.is_empty()),
            (AUTHOR, !p.author.is_empty()),
            (SUBJECT, !p.subject.is_empty()),
            (COMMENT, !p.notes.is_empty()),
            (COPYRIGHT, !p.copyright.is_empty()),
            (RATING, p.rating > 0),
        ]
        .into_iter()
        .filter_map(|(k, has)| has.then_some(k))
        .collect()
    }
}

impl Drop for Properties {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IInitializeWithStream_Impl for Properties_Impl {
    fn Initialize(&self, pstream: Ref<'_, IStream>, _grfmode: u32) -> windows::core::Result<()> {
        let bytes = crate::com::read_stream(pstream.ok()?)?;
        // Read off this thread and given up after a moment (#5959): the
        // window asking is never held up.
        *self.props.borrow_mut() = super::file_properties_within(
            bytes,
            super::PROPERTIES_WAIT,
            crate::com::Busy::new(),
        );
        Ok(())
    }
}

/// UTF-16 with its terminating zero.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A `VT_LPWSTR` value the caller frees (`PropVariantClear`).
fn string_value(s: &str) -> windows::core::Result<PROPVARIANT> {
    let w = wide(s);
    let p = unsafe { CoTaskMemAlloc(w.len() * 2) }.cast::<u16>();
    if p.is_null() {
        return Err(E_OUTOFMEMORY.into());
    }
    unsafe { std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()) };
    let mut v = PROPVARIANT::default();
    unsafe {
        let inner = &mut v.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(p);
    }
    Ok(v)
}

/// A `VT_VECTOR | VT_LPWSTR` value of `items`.
fn strings_value(items: &[String]) -> windows::core::Result<PROPVARIANT> {
    let wides: Vec<Vec<u16>> = items.iter().map(|s| wide(s)).collect();
    let ptrs: Vec<PCWSTR> = wides.iter().map(|w| PCWSTR(w.as_ptr())).collect();
    unsafe { InitPropVariantFromStringVector(Some(&ptrs)) }
}

fn u32_value(n: u32) -> PROPVARIANT {
    let mut v = PROPVARIANT::default();
    unsafe {
        let inner = &mut v.Anonymous.Anonymous;
        inner.vt = VT_UI4;
        inner.Anonymous.ulVal = n;
    }
    v
}

impl IPropertyStore_Impl for Properties_Impl {
    fn GetCount(&self) -> windows::core::Result<u32> {
        Ok(self.keys().len() as u32)
    }

    fn GetAt(&self, iprop: u32, pkey: *mut PROPERTYKEY) -> windows::core::Result<()> {
        if pkey.is_null() {
            return Err(E_POINTER.into());
        }
        let k = *self.keys().get(iprop as usize).ok_or(windows::core::Error::from(E_INVALIDARG))?;
        unsafe { *pkey = k };
        Ok(())
    }

    fn GetValue(&self, key: *const PROPERTYKEY) -> windows::core::Result<PROPVARIANT> {
        if key.is_null() {
            return Err(E_POINTER.into());
        }
        let k = unsafe { *key };
        let p = self.props.borrow();
        // A property the drawing has no value for: empty, as asked.
        let Some(p) = p.as_ref() else {
            return Ok(PROPVARIANT::default());
        };
        let text = |s: &str| {
            if s.is_empty() {
                Ok(PROPVARIANT::default())
            } else {
                string_value(s)
            }
        };
        if k == KEYWORDS && !p.keywords.is_empty() {
            strings_value(&p.keywords)
        } else if k == AUTHOR && !p.author.is_empty() {
            // System.Author is a list of names.
            strings_value(std::slice::from_ref(&p.author))
        } else if k == SUBJECT {
            text(&p.subject)
        } else if k == COMMENT {
            text(&p.notes)
        } else if k == COPYRIGHT {
            text(&p.copyright)
        } else if k == RATING && p.rating > 0 {
            Ok(u32_value(p.rating))
        } else {
            Ok(PROPVARIANT::default())
        }
    }

    fn SetValue(
        &self,
        _key: *const PROPERTYKEY,
        _propvar: *const PROPVARIANT,
    ) -> windows::core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn Commit(&self) -> windows::core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }
}

impl IPropertyStoreCapabilities_Impl for Properties_Impl {
    fn IsPropertyWritable(&self, _key: *const PROPERTYKEY) -> HRESULT {
        S_FALSE
    }
}
