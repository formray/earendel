//! Quartz PDF sink for scripts outside WinAnsi. Core Text picks installed
//! fallback faces, shapes the text and suggests line breaks in UTF-16 units.
//! No helper executables, font files, user paths or network services.
use super::Mark;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

type Ref = *const c_void;
type Release = unsafe extern "C" fn(Ref);
#[repr(C)]
struct Range {
    location: isize,
    length: isize,
}
#[repr(C)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(obj: Ref);
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, idx: isize) -> Ref;
    fn CFDictionaryGetValue(dict: Ref, key: Ref) -> Ref;
    fn CFEqual(a: Ref, b: Ref) -> u8;
    fn CFStringCreateWithCharacters(allocator: Ref, chars: *const u16, count: isize) -> Ref;
    fn CFAttributedStringCreateMutable(allocator: Ref, length: isize) -> Ref;
    fn CFAttributedStringReplaceString(text: Ref, range: Range, string: Ref);
    fn CFAttributedStringSetAttribute(text: Ref, range: Range, key: Ref, value: Ref);
    fn CFDataCreateMutable(allocator: Ref, capacity: isize) -> Ref;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, count: isize) -> Ref;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
}

#[link(name = "CoreText", kind = "framework")]
extern "C" {
    static kCTFontAttributeName: Ref;
    fn CTLineGetGlyphRuns(line: Ref) -> Ref;
    fn CTRunGetAttributes(run: Ref) -> Ref;
    fn CTRunGetStringRange(run: Ref) -> Range;
    fn CTFontCopyPostScriptName(font: Ref) -> Ref;
    fn CTFontCreateWithName(name: Ref, size: f64, transform: Ref) -> Ref;
    fn CTTypesetterCreateWithAttributedString(text: Ref) -> Ref;
    fn CTTypesetterSuggestLineBreak(setter: Ref, start: isize, width: f64) -> isize;
    fn CTLineCreateWithAttributedString(text: Ref) -> Ref;
    fn CTLineGetTypographicBounds(
        line: Ref,
        ascent: *mut f64,
        descent: *mut f64,
        leading: *mut f64,
    ) -> f64;
    fn CTLineDraw(line: Ref, context: Ref);
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGDataConsumerCreateWithCFData(data: Ref) -> Ref;
    fn CGDataConsumerRelease(consumer: Ref);
    fn CGPDFContextCreate(consumer: Ref, media: *const Rect, auxiliary: Ref) -> Ref;
    fn CGPDFContextBeginPage(context: Ref, page_info: Ref);
    fn CGPDFContextEndPage(context: Ref);
    fn CGPDFContextClose(context: Ref);
    fn CGContextRelease(context: Ref);
    fn CGContextSetTextPosition(context: Ref, x: f64, y: f64);
    fn CGContextSetRGBFillColor(context: Ref, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillRect(context: Ref, rect: Rect);
    fn CGDataProviderCreateWithCFData(data: Ref) -> Ref;
    fn CGDataProviderRelease(provider: Ref);
    fn CGPDFDocumentCreateWithProvider(provider: Ref) -> Ref;
    fn CGPDFDocumentRelease(document: Ref);
    fn CGPDFDocumentGetNumberOfPages(document: Ref) -> usize;
    fn CGPDFDocumentGetPage(document: Ref, index: usize) -> Ref;
    fn CGPDFPageGetDictionary(page: Ref) -> Ref;
    fn CGPDFDictionaryGetDictionary(
        dict: Ref,
        key: *const std::ffi::c_char,
        value: *mut Ref,
    ) -> bool;
    fn CGPDFDictionaryGetObject(dict: Ref, key: *const std::ffi::c_char, value: *mut Ref) -> bool;
}

// Each Create result owns exactly one retain. Get results remain borrowed.
struct Owned(Ref, Release);
impl Owned {
    unsafe fn new(value: Ref, release: Release) -> Option<Self> {
        (!value.is_null()).then(|| Self(value, release))
    }
    unsafe fn cf(value: Ref) -> Option<Self> {
        Self::new(value, CFRelease)
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) }
    }
}

fn attributed(chars: &[u16], size: f64, bold: bool) -> Option<Owned> {
    // Quartz's CID-keyed Japanese and Korean system fonts depend on external
    // CMaps. Prefer an installed Unicode TrueType face for searchable CJK.
    let cjk = chars.iter().any(
        |c| matches!(*c,0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xffef),
    );
    let face: Vec<_> = if cjk {
        "ArialUnicodeMS"
    } else if bold {
        "Helvetica-Bold"
    } else {
        "Helvetica"
    }
    .encode_utf16()
    .collect();
    // CFString copies the slices. CFAttributedString retains the font. Both
    // ranges are expressed in UTF-16 units and cover the indicated string.
    unsafe {
        let name = Owned::cf(CFStringCreateWithCharacters(
            null(),
            face.as_ptr(),
            face.len() as isize,
        ))?;
        let font = Owned::cf(CTFontCreateWithName(name.0, size, null()))?;
        let len = chars.len() as isize;
        let string = Owned::cf(CFStringCreateWithCharacters(null(), chars.as_ptr(), len))?;
        let text = Owned::cf(CFAttributedStringCreateMutable(null(), 0))?;
        CFAttributedStringReplaceString(
            text.0,
            Range {
                location: 0,
                length: 0,
            },
            string.0,
        );
        CFAttributedStringSetAttribute(
            text.0,
            Range {
                location: 0,
                length: len,
            },
            kCTFontAttributeName,
            font.0,
        );
        Some(text)
    }
}

fn line(s: &str, size: f64, bold: bool) -> Option<Owned> {
    let text = attributed(&s.encode_utf16().collect::<Vec<_>>(), size, bold)?;
    unsafe { Owned::cf(CTLineCreateWithAttributedString(text.0)) }
}

/// LastResort paints a generic box. Identify just those runs after system
/// fallback, before wrapping, leaving shaped sequences and other scripts alone.
pub(super) fn visible(text: &str) -> Option<String> {
    let name: Vec<_> = "LastResort".encode_utf16().collect();
    let mut out = String::with_capacity(text.len());
    // Run indices refer to UTF-16 string positions, even for RTL runs in
    // reverse visual order. All Get references borrow the enclosing line.
    unsafe {
        let missing = Owned::cf(CFStringCreateWithCharacters(
            null(),
            name.as_ptr(),
            name.len() as isize,
        ))?;
        for part in text.split_inclusive('\n') {
            if !part.chars().any(super::outside_winansi) {
                out.push_str(part);
                continue;
            }
            let chars: Vec<_> = part.encode_utf16().collect();
            let attr = attributed(&chars, 11., false)?;
            let l = Owned::cf(CTLineCreateWithAttributedString(attr.0))?;
            let runs = CTLineGetGlyphRuns(l.0);
            let mut ranges = vec![];
            for i in 0..CFArrayGetCount(runs) {
                let run = CFArrayGetValueAtIndex(runs, i);
                let font = CFDictionaryGetValue(CTRunGetAttributes(run), kCTFontAttributeName);
                if font.is_null() {
                    return None;
                }
                let font_name = Owned::cf(CTFontCopyPostScriptName(font))?;
                if CFEqual(font_name.0, missing.0) != 0 {
                    let Range { location, length } = CTRunGetStringRange(run);
                    let start = usize::try_from(location).ok()?;
                    ranges.push((start, start.checked_add(usize::try_from(length).ok()?)?));
                }
            }
            if ranges.is_empty() {
                out.push_str(part);
                continue;
            }
            ranges.sort_unstable();
            let mut cursor = 0;
            for (start, end) in ranges {
                out.push_str(&String::from_utf16(chars.get(cursor..start)?).ok()?);
                for c in String::from_utf16(chars.get(start..end)?).ok()?.chars() {
                    out.push_str(&format!("[U+{:04X}]", c as u32));
                }
                cursor = end;
            }
            out.push_str(&String::from_utf16(chars.get(cursor..)?).ok()?);
        }
    }
    Some(out)
}

pub(super) fn width(s: &str, size: f64, bold: bool) -> Option<f64> {
    let l = line(s, size, bold)?;
    Some(unsafe { CTLineGetTypographicBounds(l.0, null_mut(), null_mut(), null_mut()) })
}

pub(super) fn wrap(s: &str, size: f64, bold: bool, width: f64) -> Option<Vec<String>> {
    let mut lines = vec![];
    for part in s.split('\n') {
        if part.is_empty() {
            lines.push(String::new());
            continue;
        }
        let chars: Vec<_> = part.encode_utf16().collect();
        let text = attributed(&chars, size, bold)?;
        let setter = unsafe { Owned::cf(CTTypesetterCreateWithAttributedString(text.0))? };
        let mut start = 0;
        while start < chars.len() {
            let count = unsafe { CTTypesetterSuggestLineBreak(setter.0, start as isize, width) };
            if count <= 0 {
                return None;
            }
            let end = start.checked_add(count as usize)?;
            let row = String::from_utf16(chars.get(start..end)?).ok()?;
            lines.push(row.trim_end().to_owned());
            start = end;
        }
    }
    Some(lines)
}

pub(super) fn render(pages: &[Vec<Mark>]) -> Option<Vec<u8>> {
    let a4 = Rect {
        x: 0.,
        y: 0.,
        width: 595.,
        height: 842.,
    };
    // The consumer appends to data until the PDF is closed. All page and
    // drawing calls use the live context on this thread, in Quartz coordinates.
    unsafe {
        let data = Owned::cf(CFDataCreateMutable(null(), 0))?;
        let sink = Owned::new(
            CGDataConsumerCreateWithCFData(data.0),
            CGDataConsumerRelease,
        )?;
        let pdf = Owned::new(CGPDFContextCreate(sink.0, &a4, null()), CGContextRelease)?;
        let ctx = pdf.0;
        for page in pages {
            CGPDFContextBeginPage(ctx, null());
            for mark in page {
                match mark {
                    Mark::Text {
                        font,
                        size,
                        x,
                        y,
                        text,
                    } => {
                        let row = line(text, *size, *font == "F2")?;
                        CGContextSetRGBFillColor(ctx, 0., 0., 0., 1.);
                        CGContextSetTextPosition(ctx, *x, *y as f64);
                        CTLineDraw(row.0, ctx);
                    }
                    Mark::Rule { bottom, header } => {
                        let y = *bottom as f64;
                        if let Some(h) = header {
                            CGContextSetRGBFillColor(ctx, 0.89, 0.92, 0.95, 1.);
                            CGContextFillRect(
                                ctx,
                                Rect {
                                    x: 50.,
                                    y,
                                    width: 495.,
                                    height: *h as f64,
                                },
                            );
                        }
                        CGContextSetRGBFillColor(ctx, 0.78, 0.78, 0.78, 1.);
                        CGContextFillRect(
                            ctx,
                            Rect {
                                x: 50.,
                                y,
                                width: 495.,
                                height: 0.4,
                            },
                        );
                    }
                }
            }
            CGPDFContextEndPage(ctx);
        }
        CGPDFContextClose(ctx);
        let len = CFDataGetLength(data.0);
        let bytes = CFDataGetBytePtr(data.0);
        if len <= 0 || bytes.is_null() {
            return None;
        }
        Some(std::slice::from_raw_parts(bytes, len as usize).to_vec())
    }
}

/// Quartz compresses text operators. Open the complete page tree instead
/// of regex-matching an uncompressed stream. Pages and dictionaries are
/// borrowed only until the owning document is released.
pub(super) fn readable(bytes: &[u8]) -> bool {
    unsafe {
        let Some(data) = Owned::cf(CFDataCreate(null(), bytes.as_ptr(), bytes.len() as isize))
        else {
            return false;
        };
        let Some(provider) = Owned::new(
            CGDataProviderCreateWithCFData(data.0),
            CGDataProviderRelease,
        ) else {
            return false;
        };
        let Some(doc) = Owned::new(
            CGPDFDocumentCreateWithProvider(provider.0),
            CGPDFDocumentRelease,
        ) else {
            return false;
        };
        let mut visible = false;
        for index in 1..=CGPDFDocumentGetNumberOfPages(doc.0) {
            let page = CGPDFDocumentGetPage(doc.0, index);
            if page.is_null() {
                return false;
            }
            let dict = CGPDFPageGetDictionary(page);
            let mut resources = null();
            let mut entry = null();
            if !dict.is_null()
                && CGPDFDictionaryGetObject(dict, c"Contents".as_ptr(), &mut entry)
                && CGPDFDictionaryGetDictionary(dict, c"Resources".as_ptr(), &mut resources)
                && (CGPDFDictionaryGetObject(resources, c"Font".as_ptr(), &mut entry)
                    || CGPDFDictionaryGetObject(resources, c"XObject".as_ptr(), &mut entry))
            {
                visible = true;
            }
        }
        visible
    }
}
