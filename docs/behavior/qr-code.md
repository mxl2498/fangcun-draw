# QR codes

Object > Insert > QR Code places a QR code object at the centre of the
page at once, selected, and opens Properties. The object is a group of
two children made from its settings: the background (a square over the
code and a quiet zone of 2 pixels on every side) and the dark pixels
(one path, each row's runs of dark pixels a rectangle). Ungroup turns it
into those two plain objects.

## Properties

With a QR code object selected, Properties shows a QR Code section first
(its button a small QR picture):

- The kind of content: URL, Email, Phone number, SMS, Contact (vCard),
  Text, Location or Pix payment, and its fields. What the code holds:
  - URL and Text: the text as typed.
  - Email: `MATMSG:TO:address;SUB:subject;BODY:message;;`.
  - Phone number: `tel:number`.
  - SMS: `SMSTO:number:message`.
  - Contact: a vCard 3.0 with N, FN and, when filled in, ORG, TEL, EMAIL,
    URL and ADR.
  - Location: `geo:latitude,longitude`.
  - Pix payment (Brazilian instant payments): Pix key, receiver name,
    city, and optionally amount, reference and message, written as the
    merchant-presented payment code: tag, two-digit length and value for
    the payload format (01), the account (`br.gov.bcb.pix`, the key, the
    message), category 0000, currency 986, the amount with two decimals
    (a comma or a point typed), country BR, name (25 characters), city
    (15), the reference (letters and digits, up to 25, `***` when empty)
    and a CRC-16 (CCITT, start 0xFFFF) of all before it. Accents are
    taken off names; a key typed as a tax number with dots, dashes or
    slashes keeps its digits, a phone key its `+` and digits. No code
    until key, name and city are filled in
    (`document::tests::pix_codes_are_written_as_banks_read_them`, checked
    against the layout's published example).
  Changing the kind keeps the fields both kinds share (the phone number
  from Phone number to SMS); the others start empty. A field is applied
  when it loses the focus. A kind whose fields make no content yet (Email
  picked on a URL code: nothing carries over) stays picked, its fields
  ready to fill in, with "Enter the text to encode." in red; the object
  keeps its code, and nothing goes into the history, until the fields
  make content, which makes the code of the new kind (#1845). Emptying
  the fields works the same way.
- Pixel fill and Background fill (any fill), Pixel outline (none at
  first), Pixel size (2.5 mm at first, 0.1 to 50 mm).
- Validate: draws the code with its fills' brightness and reads it back
  with a QR decoder; green "The code reads back correctly.", or red when
  the pixels are not clearly darker than the background, nothing
  readable is found, or it reads as other content.

Each change makes the children again at the same top-left corner, in one
undo step ("QR Code"); the group's transform (moved, scaled, rotated)
stays. Content that cannot be encoded (nothing filled in, too much for a
code) changes nothing and is shown in red.

New objects encode `https://github.com/tracedraw/tracedraw`, black on white.

## Error correction, margin and frame (#4637)

- **Error correction**: Automatic (medium, or high with room kept for a
  logo), Low (7 %, the smallest code), Medium (15 %), Medium-high (25 %)
  or High (30 %, the largest code). The level changes the number of
  pixels; Validate reads every level back.
- **Margin**: the light quiet zone round the code, in the document's
  unit; two pixels unless set, 0 puts the code at the object's edge.
- **Frame line** (Border and Label frames): its width; 0.6 of a pixel
  unless set. **Text size** (Label frame): the band's text in points;
  sized to the band unless set.
- Square pixels are always one merged outline per patch of touching
  pixels, so a code is never a grid of separate squares.
- Saved in `qr` as `ec`, `margin_mm`, `frame_width_mm` and
  `frame_text_pt`, written only when set
  (`error_correction_margin_and_frame_settings`).

## Files

- `.tdraw`: the group keeps its settings in `qr` (kind, fields,
  `pixel_mm`, `dark`, `light`, `outline`); older files without it read
  as before.
- `.cdr` and other formats: written as the group of its two shapes.

## Checks (tests in `qr.rs`)

- Insert places a selected group of two children whose code reads back
  as its content.
- Editing the kind, fields, pixel size and fill makes the code again at
  the same corner with the new fill and side, in one undo step; empty
  content changes nothing.
- Each kind writes the form above, and a code of every kind reads back;
  fields shared by name carry over.
- Every kind can be picked from a new URL code and filled in field by
  field; until its fields make content the object keeps its code with
  no undo step (`every_kind_can_be_picked_and_filled_in`, #1845).
- Validate reports grey on white and white on black as unreadable.
- The settings survive `.tdraw`; a version 27 `.cdr` reads back the
  group of two shapes.

## Wi-Fi network (#4987)

The Wi-Fi network kind takes the network name, the password and the
security (WPA, WEP or none; left empty it is WPA with a password and none
without) and writes `WIFI:T:<security>;S:<name>;P:<password>;;`, the form
phone cameras offer to join, with `\`, `;`, `,`, `:` and `"` escaped by a
backslash. With no name the code stays empty (test
`each_kind_writes_the_form_scanners_read`).

## Merge QR codes

Object > Insert > Merge QR codes has no shortcut. Pick or drop one readable code on each payment button. Check both decoded strings. Each is re-encoded locally at correction level H. The default 256 px square doubles or halves between 64 and 4096 px, scaling the offsets with it. The lower code has a two-module margin. The upper code defaults to Alipay, half size with half the margin, at (128, 128). Clear half the height of its lower right quadrant from the bottom before rotating 180 degrees. The axis, direction, fraction and quarter turns are adjustable. Center mode instead uses 42% width, a margin capped at one module, a 4 px white border and 4 px radius.

Optional colored backgrounds add 13% each side, 41% above and 17% below. Custom images scale to twice the QR width at 100% and center the overlay. Save exports merged_qr.png without modifying the drawing. Overlap, cropping and low contrast may prevent scanning. Test both apps and confirm the recipients before use.
