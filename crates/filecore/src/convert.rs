//! Zakladni konverze souboru - cista Rust, bez externich programu.
//!
//! * obrazky: JPG / PNG / WebP / BMP mezi sebou, obrazek -> PDF, obrazek -> SVG
//!   (SVG obrazek jen obaluje - nejde o vektorizaci),
//! * Word (.docx) -> PDF: vestavene (text, tucne, nadpisy, seznamy, tabulky jako radky).
//!   Kdyz je v pocitaci LibreOffice, pouzije se misto toho on - ten zachova vzhled,
//! * textove soubory (.txt, .md, .csv, .json ...) -> PDF.
//!
//! Vysledek vzdy vznikne vedle zdroje pod volnym jmenem (puvodni soubor se nemeni).

use crate::ops::unique_target;
use flate2::{write::ZlibEncoder, Compression};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgb, RgbImage};
use serde::Serialize;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};

const IMAGE_MAX: u64 = 128 * 1024 * 1024;
const DOCX_MAX: u64 = 64 * 1024 * 1024;
const TEXT_MAX: u64 = 8 * 1024 * 1024;

/// Jedna nabizena konverze: `id` je pripona cile ("pdf", "png"...), `label` text do menu.
#[derive(Debug, Clone, Serialize)]
pub struct ConvertOption {
    pub id: String,
    pub label: String,
}

/// Vysledek: cesta k novemu souboru a pripadna poznamka pro uzivatele (omezeni konverze).
#[derive(Debug, Clone, Serialize)]
pub struct ConvertResult {
    pub path: PathBuf,
    pub note: Option<String>,
}

fn bad<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Image,
    Docx,
    Office,
    Text,
}

fn classify(ext: &str) -> Option<Kind> {
    match ext {
        "jpg" | "jpeg" | "png" | "webp" | "bmp" | "gif" => Some(Kind::Image),
        "docx" => Some(Kind::Docx),
        "doc" | "odt" | "rtf" | "pptx" | "ppt" | "odp" | "xlsx" | "xls" | "ods" => Some(Kind::Office),
        "txt" | "md" | "log" | "csv" | "tsv" | "json" | "ini" | "cfg" | "yaml" | "yml" | "toml"
        | "rs" | "py" | "js" => Some(Kind::Text),
        _ => None,
    }
}

fn norm_ext(ext: &str) -> &str {
    if ext == "jpeg" { "jpg" } else { ext }
}

fn opt(id: &str, label: &str) -> ConvertOption {
    ConvertOption { id: id.into(), label: label.into() }
}

/// Na co jde soubor s danou priponou prevest (prazdne = nic).
pub fn convert_options(ext: &str) -> Vec<ConvertOption> {
    let ext = ext.to_lowercase();
    match classify(&ext) {
        Some(Kind::Image) => {
            let mut v = Vec::new();
            for (id, label) in [("png", "PNG"), ("jpg", "JPG"), ("webp", "WebP"), ("bmp", "BMP")] {
                if norm_ext(&ext) != id {
                    v.push(opt(id, label));
                }
            }
            v.push(opt("pdf", "PDF"));
            v.push(opt("svg", "SVG (obrázek vložený do SVG)"));
            v
        }
        Some(Kind::Docx) | Some(Kind::Text) => vec![opt("pdf", "PDF")],
        Some(Kind::Office) if soffice().is_some() => vec![opt("pdf", "PDF")],
        _ => Vec::new(),
    }
}

/// Prevede soubor na `target` (pripona cile z `convert_options`). Vysledek vznikne vedle zdroje.
pub fn convert_file<P: AsRef<Path>>(src: P, target: &str) -> io::Result<ConvertResult> {
    let src = src.as_ref();
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let target = target.to_lowercase();
    let kind = classify(&ext).ok_or_else(|| invalid("Tenhle typ souboru neumím převádět"))?;
    if !convert_options(&ext).iter().any(|o| o.id == target) {
        return Err(invalid("Tuhle konverzi neumím"));
    }
    let md = fs::metadata(src)?;
    if !md.is_file() {
        return Err(invalid("Převádět jde jen soubory, ne složky"));
    }

    let (bytes, note) = match kind {
        Kind::Image => {
            if md.len() > IMAGE_MAX {
                return Err(invalid("Obrázek je na převod moc velký"));
            }
            let (img, rotated) = load_image(src)?;
            match target.as_str() {
                "pdf" => (image_pdf(&img, matches!(ext.as_str(), "jpg" | "jpeg"))?, None),
                "svg" => (
                    svg_bytes(src, &ext, &img, rotated)?,
                    Some("Obrázek je do SVG jen vložený (nejde o vektorizaci, zůstává z pixelů).".to_string()),
                ),
                other => (encode_image(&img, other)?, None),
            }
        }
        Kind::Docx | Kind::Office => {
            if md.len() > DOCX_MAX {
                return Err(invalid("Dokument je na převod moc velký"));
            }
            let mut fallback_note = None;
            let mut done = None;
            if let Some(lo) = soffice() {
                match soffice_to_pdf(&lo, src) {
                    Ok(b) => done = Some(b),
                    Err(e) => fallback_note = Some(format!("LibreOffice selhal ({e}), použil jsem vestavěný převod. ")),
                }
            }
            match done {
                Some(b) => (b, None),
                None if kind == Kind::Docx => {
                    let paras = docx_paras(src)?;
                    let b = render_pdf(&paras)?;
                    let note = format!(
                        "{}Vestavěný převod zachová text, tučné písmo, nadpisy a seznamy; obrázky a přesné rozvržení ne. S nainstalovaným LibreOffice bude výsledek věrnější.",
                        fallback_note.unwrap_or_default()
                    );
                    (b, Some(note))
                }
                None => return Err(invalid("Tenhle formát jde převést jen s nainstalovaným LibreOffice")),
            }
        }
        Kind::Text => {
            if md.len() > TEXT_MAX {
                return Err(invalid("Textový soubor je na převod moc velký (limit 8 MB)"));
            }
            let raw = fs::read(src)?;
            let text = String::from_utf8_lossy(&raw);
            let text = text.trim_start_matches('\u{feff}');
            let paras: Vec<Para> = text
                .lines()
                .map(|l| Para::plain(l.replace('\t', "    "), 10.0))
                .collect();
            (render_pdf(&paras)?, None)
        }
    };

    let dir = src.parent().unwrap_or_else(|| Path::new("."));
    let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("soubor");
    let out = unique_target(dir, OsStr::new(&format!("{stem}.{target}")));
    fs::write(&out, &bytes)?;
    Ok(ConvertResult { path: out, note })
}

/* ---------------------------------------------------------------- obrazky */

/// Nacte obrazek vcetne EXIF otoceni. Druha hodnota: bylo treba obrazek otocit?
fn load_image(path: &Path) -> io::Result<(DynamicImage, bool)> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()
        .map_err(bad)?;
    let orientation = decoder.orientation().ok();
    let mut img = DynamicImage::from_decoder(decoder).map_err(bad)?;
    let mut rotated = false;
    if let Some(o) = orientation {
        if o != image::metadata::Orientation::NoTransforms {
            rotated = true;
            img.apply_orientation(o);
        }
    }
    Ok((img, rotated))
}

/// Pruhlednost se pro JPG a PDF bez pruhlednosti prelozi na bile pozadi.
fn flatten_on_white(img: &DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (x, y, p) in rgba.enumerate_pixels() {
        let a = p[3] as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        out.put_pixel(x, y, Rgb([mix(p[0]), mix(p[1]), mix(p[2])]));
    }
    out
}

fn encode_jpeg(rgb: RgbImage, quality: u8) -> io::Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    DynamicImage::ImageRgb8(rgb).write_with_encoder(enc).map_err(bad)?;
    Ok(out.into_inner())
}

fn encode_image(img: &DynamicImage, fmt: &str) -> io::Result<Vec<u8>> {
    if fmt == "jpg" {
        return encode_jpeg(flatten_on_white(img), 92);
    }
    let format = match fmt {
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        _ => return Err(invalid("Neznámý cílový formát")),
    };
    // WebP encoder umi jen 8bit RGB(A); u ostatnich je bezpecne taky normalizovat
    let norm = if img.color().has_alpha() {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };
    let mut out = Cursor::new(Vec::new());
    norm.write_to(&mut out, format).map_err(bad)?;
    Ok(out.into_inner())
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len() / 3 * 4 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

fn svg_bytes(src: &Path, ext: &str, img: &DynamicImage, rotated: bool) -> io::Result<Vec<u8>> {
    let (mime, data) = match ext {
        "jpg" | "jpeg" if !rotated => ("image/jpeg", fs::read(src)?),
        "jpg" | "jpeg" => ("image/jpeg", encode_image(img, "jpg")?),
        "png" if !rotated => ("image/png", fs::read(src)?),
        _ => ("image/png", encode_image(img, "png")?),
    };
    let (w, h) = (img.width(), img.height());
    let svg = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n  <image width=\"{w}\" height=\"{h}\" xlink:href=\"data:{mime};base64,{}\"/>\n</svg>\n",
        base64(&data)
    );
    Ok(svg.into_bytes())
}

/* ------------------------------------------------------------------- PDF */

struct PdfDoc {
    objs: Vec<Vec<u8>>,
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::default());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn stream_obj(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    v.extend_from_slice(data);
    v.extend_from_slice(b"\nendstream");
    v
}

impl PdfDoc {
    fn new() -> Self {
        PdfDoc { objs: Vec::new() }
    }
    fn reserve(&mut self) -> usize {
        self.objs.push(Vec::new());
        self.objs.len()
    }
    fn set(&mut self, id: usize, body: Vec<u8>) {
        self.objs[id - 1] = body;
    }
    fn add(&mut self, body: Vec<u8>) -> usize {
        let id = self.reserve();
        self.set(id, body);
        id
    }
    fn finish(self, root: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(self.objs.len());
        for (i, body) in self.objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", self.objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root {root} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                self.objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}

/// Jedna stranka s jednim obrazkem (velikost stranky = velikost obrazku).
fn image_pdf(img: &DynamicImage, jpeg_source: bool) -> io::Result<Vec<u8>> {
    let (w, h) = (img.width(), img.height());
    let mut doc = PdfDoc::new();
    let pages = doc.reserve();
    let mut extra = String::new();
    let (filter, data) = if jpeg_source || !img.color().has_alpha() && w * h > 4_000_000 {
        // fotky zustanou jako JPEG - jinak by PDF narostlo
        ("/Filter /DCTDecode", encode_jpeg(flatten_on_white(img), 92)?)
    } else {
        ("/Filter /FlateDecode", zlib(flatten_or_rgb(img).as_raw()))
    };
    if filter.contains("Flate") && img.color().has_alpha() {
        let alpha: Vec<u8> = img.to_rgba8().pixels().map(|p| p[3]).collect();
        let sm = doc.add(stream_obj(
            &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode"),
            &zlib(&alpha),
        ));
        let _ = write!(extra, " /SMask {sm} 0 R");
    }
    let im = doc.add(stream_obj(
        &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 {filter}{extra}"),
        &data,
    ));
    let mut scale = 0.75f32; // 96 dpi -> body
    let longest = w.max(h) as f32 * scale;
    if longest > 14400.0 {
        scale *= 14400.0 / longest;
    }
    let (pw, ph) = (w as f32 * scale, h as f32 * scale);
    let content = format!("q {pw:.2} 0 0 {ph:.2} 0 0 cm /Im0 Do Q");
    let c = doc.add(stream_obj("/Filter /FlateDecode", &zlib(content.as_bytes())));
    let page = doc.add(
        format!("<< /Type /Page /Parent {pages} 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 {im} 0 R >> >> /Contents {c} 0 R >>")
            .into_bytes(),
    );
    doc.set(pages, format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>").into_bytes());
    let root = doc.add(format!("<< /Type /Catalog /Pages {pages} 0 R >>").into_bytes());
    Ok(doc.finish(root))
}

/// RGB bez alfy (alfa jde zvlast jako SMask).
fn flatten_or_rgb(img: &DynamicImage) -> RgbImage {
    img.to_rgb8()
}

/* ---- fonty ---- */

/// Dvojice (normalni, tucny) - tucny muze byt prazdny. Prvni existujici dvojice vyhrava.
fn font_candidates() -> Vec<(String, String)> {
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let w = |f: &str| format!("{win}\\Fonts\\{f}");
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    vec![
        (w("arial.ttf"), w("arialbd.ttf")),
        (w("segoeui.ttf"), w("segoeuib.ttf")),
        (w("calibri.ttf"), w("calibrib.ttf")),
        (w("tahoma.ttf"), w("tahomabd.ttf")),
        s("/system/fonts/Roboto-Regular.ttf", "/system/fonts/Roboto-Bold.ttf"),
        s("/system/fonts/NotoSans-Regular.ttf", "/system/fonts/NotoSans-Bold.ttf"),
        s("/system/fonts/Roboto[wdth,wght].ttf", ""),
        s("/system/fonts/DroidSans.ttf", "/system/fonts/DroidSans-Bold.ttf"),
        s("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
        s("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf", "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"),
        s("/usr/share/fonts/TTF/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf"),
        s("/Library/Fonts/Arial.ttf", "/Library/Fonts/Arial Bold.ttf"),
        s("/System/Library/Fonts/Supplemental/Arial.ttf", "/System/Library/Fonts/Supplemental/Arial Bold.ttf"),
    ]
}

/// Nacte systemovy font (a pripadne jeho tucnou variantu).
fn load_fonts() -> io::Result<Vec<Vec<u8>>> {
    for (reg, bold) in font_candidates() {
        let Ok(r) = fs::read(&reg) else { continue };
        if ttf_parser::Face::parse(&r, 0).is_err() {
            continue;
        }
        let mut v = vec![r];
        if !bold.is_empty() {
            if let Ok(b) = fs::read(&bold) {
                if ttf_parser::Face::parse(&b, 0).is_ok() {
                    v.push(b);
                }
            }
        }
        return Ok(v);
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "V systému jsem nenašel žádný použitelný TrueType font pro PDF",
    ))
}

struct FontEmb<'a> {
    data: &'a [u8],
    face: ttf_parser::Face<'a>,
    upm: f32,
    used: BTreeMap<u16, (char, u32)>, // gid -> (znak, sirka v 1/1000 em)
}

impl<'a> FontEmb<'a> {
    fn new(data: &'a [u8]) -> io::Result<Self> {
        let face = ttf_parser::Face::parse(data, 0).map_err(bad)?;
        let upm = (face.units_per_em() as f32).max(1.0);
        Ok(FontEmb { data, face, upm, used: BTreeMap::new() })
    }
    fn gid(&self, c: char) -> u16 {
        let c = if c == '\u{a0}' { ' ' } else { c };
        self.face
            .glyph_index(c)
            .or_else(|| self.face.glyph_index('?'))
            .map(|g| g.0)
            .unwrap_or(0)
    }
    fn adv(&self, c: char) -> f32 {
        self.face
            .glyph_hor_advance(ttf_parser::GlyphId(self.gid(c)))
            .unwrap_or(0) as f32
            / self.upm
    }
    fn width(&self, text: &str) -> f32 {
        text.chars().map(|c| self.adv(c)).sum()
    }
    /// Text -> hex glyphu pro Identity-H a zapamatuje si pouzite glyfy (kvuli /W a ToUnicode).
    fn encode(&mut self, text: &str) -> String {
        let mut s = String::with_capacity(text.len() * 4);
        for c in text.chars() {
            let g = self.gid(c);
            let w = (self.adv(c) * 1000.0).round() as u32;
            self.used.entry(g).or_insert((c, w));
            let _ = write!(s, "{g:04X}");
        }
        s
    }
    fn emit(&self, doc: &mut PdfDoc, id: usize, name: &str) {
        let k = 1000.0 / self.upm;
        let ff = doc.add(stream_obj(
            &format!("/Filter /FlateDecode /Length1 {}", self.data.len()),
            &zlib(self.data),
        ));
        let bb = self.face.global_bounding_box();
        let fd = doc.add(
            format!(
                "<< /Type /FontDescriptor /FontName /{name} /Flags 32 /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {ff} 0 R >>",
                (bb.x_min as f32 * k) as i32,
                (bb.y_min as f32 * k) as i32,
                (bb.x_max as f32 * k) as i32,
                (bb.y_max as f32 * k) as i32,
                (self.face.ascender() as f32 * k) as i32,
                (self.face.descender() as f32 * k) as i32,
                (self.face.capital_height().unwrap_or(self.face.ascender()) as f32 * k) as i32,
            )
            .into_bytes(),
        );
        let mut w = String::from("[");
        for (g, (_, width)) in &self.used {
            let _ = write!(w, " {g} [{width}]");
        }
        w.push_str(" ]");
        let cid = doc.add(
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {fd} 0 R /DW 1000 /W {w} /CIDToGIDMap /Identity >>"
            )
            .into_bytes(),
        );
        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let entries: Vec<_> = self.used.iter().collect();
        for chunk in entries.chunks(100) {
            let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
            for (g, (c, _)) in chunk {
                let mut buf = [0u16; 2];
                let hex: String = c.encode_utf16(&mut buf).iter().map(|u| format!("{u:04X}")).collect();
                let _ = writeln!(cmap, "<{g:04X}> <{hex}>");
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        let tu = doc.add(stream_obj("/Filter /FlateDecode", &zlib(cmap.as_bytes())));
        doc.set(
            id,
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tu} 0 R >>"
            )
            .into_bytes(),
        );
    }
}

/* ---- sazba textu ---- */

struct Para {
    spans: Vec<(bool, String)>, // (tucne?, text)
    size: f32,
    indent: f32,
    before: f32,
    after: f32,
    page_break_after: bool,
}

impl Para {
    fn plain(text: String, size: f32) -> Para {
        Para { spans: vec![(false, text)], size, indent: 0.0, before: 0.0, after: 0.0, page_break_after: false }
    }
}

type Seg = (usize, String, f32); // (font, text, sirka v pt)

#[derive(Default)]
struct Line {
    segs: Vec<Seg>,
    w: f32,
}

impl Line {
    fn add(&mut self, font: usize, text: String, w: f32) {
        self.w += w;
        match self.segs.last_mut() {
            Some(last) if last.0 == font => {
                last.1.push_str(&text);
                last.2 += w;
            }
            _ => self.segs.push((font, text, w)),
        }
    }
}

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 56.7;

type Word = Vec<(usize, String)>;

fn word_width(fonts: &[FontEmb], w: &Word, size: f32) -> f32 {
    w.iter().map(|(f, t)| fonts[*f].width(t) * size).sum()
}

/// Rozdeli moc dlouhe slovo po znacich tak, aby se kazdy kus vesel na radek.
fn split_word(fonts: &[FontEmb], w: Word, size: f32, avail: f32) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut cur: Word = Vec::new();
    let mut cur_w = 0.0;
    for (f, t) in w {
        for c in t.chars() {
            let cw = fonts[f].adv(c) * size;
            if cur_w + cw > avail && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur_w = 0.0;
            }
            match cur.last_mut() {
                Some(l) if l.0 == f => l.1.push(c),
                _ => cur.push((f, c.to_string())),
            }
            cur_w += cw;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn layout_para(fonts: &[FontEmb], p: &Para, avail: f32) -> Vec<Line> {
    let pick = |bold: bool| if bold && fonts.len() > 1 { 1 } else { 0 };
    // slova (None = vynuceny konec radku)
    let mut words: Vec<Option<Word>> = Vec::new();
    let mut cur: Word = Vec::new();
    for (bold, text) in &p.spans {
        let f = pick(*bold);
        let mut buf = String::new();
        for c in text.chars() {
            match c {
                ' ' => {
                    if !buf.is_empty() {
                        cur.push((f, std::mem::take(&mut buf)));
                    }
                    words.push(Some(std::mem::take(&mut cur)));
                }
                '\n' => {
                    if !buf.is_empty() {
                        cur.push((f, std::mem::take(&mut buf)));
                    }
                    words.push(Some(std::mem::take(&mut cur)));
                    words.push(None);
                }
                c if c.is_control() => {}
                c => buf.push(c),
            }
        }
        if !buf.is_empty() {
            cur.push((f, buf));
        }
    }
    words.push(Some(cur));

    let space_w = fonts[0].adv(' ') * p.size;
    let mut lines: Vec<Line> = Vec::new();
    let mut line = Line::default();
    let mut started = false;
    for w in words {
        let Some(word) = w else {
            lines.push(std::mem::take(&mut line));
            started = false;
            continue;
        };
        let ww = word_width(fonts, &word, p.size);
        let pieces = if ww > avail { split_word(fonts, word, p.size, avail) } else { vec![word] };
        for (k, piece) in pieces.into_iter().enumerate() {
            let pw = word_width(fonts, &piece, p.size);
            let sp = if started { space_w } else { 0.0 };
            if started && (k > 0 || line.w + sp + pw > avail) {
                lines.push(std::mem::take(&mut line));
                started = false;
            }
            let sep = started;
            if piece.is_empty() {
                if sep {
                    line.add(0, " ".into(), space_w);
                }
            } else {
                for (i, (f, t)) in piece.into_iter().enumerate() {
                    let text = if i == 0 && sep { format!(" {t}") } else { t };
                    let w = fonts[f].width(&text) * p.size;
                    line.add(f, text, w);
                }
            }
            started = true;
        }
    }
    lines.push(line);
    lines
}

#[allow(unused_assignments)]
fn render_pdf(paras: &[Para]) -> io::Result<Vec<u8>> {
    let font_data = load_fonts()?;
    let mut fonts = Vec::new();
    for d in &font_data {
        fonts.push(FontEmb::new(d)?);
    }

    let mut pages: Vec<String> = Vec::new();
    let mut content = String::new();
    let mut y = PAGE_H - MARGIN;
    let mut at_top = true;
    macro_rules! new_page {
        () => {{
            pages.push(std::mem::take(&mut content));
            y = PAGE_H - MARGIN;
            at_top = true;
        }};
    }
    for p in paras {
        if !at_top {
            y -= p.before;
        }
        let avail = PAGE_W - 2.0 * MARGIN - p.indent;
        let lh = p.size * 1.3;
        for line in layout_para(&fonts, p, avail) {
            if y - lh < MARGIN && !at_top {
                new_page!();
            }
            let baseline = y - p.size;
            let mut x = MARGIN + p.indent;
            for (f, text, w) in &line.segs {
                let hex = fonts[*f].encode(text);
                let _ = writeln!(content, "BT /F{} {:.2} Tf {:.2} {:.2} Td <{hex}> Tj ET", f + 1, p.size, x, baseline);
                x += w;
            }
            y -= lh;
            at_top = false;
        }
        y -= p.after;
        if p.page_break_after {
            new_page!();
        }
        if pages.len() > 5000 {
            return Err(invalid("Dokument má přes 5000 stránek, to je na převod moc"));
        }
    }
    if !content.is_empty() || pages.is_empty() {
        pages.push(content);
    }

    let mut doc = PdfDoc::new();
    let pages_id = doc.reserve();
    let font_ids: Vec<usize> = fonts.iter().map(|_| doc.reserve()).collect();
    for (i, f) in fonts.iter().enumerate() {
        f.emit(&mut doc, font_ids[i], &format!("EmbeddedFont{}", i + 1));
    }
    let res: String = font_ids
        .iter()
        .enumerate()
        .map(|(i, id)| format!("/F{} {id} 0 R ", i + 1))
        .collect();
    let mut kids = String::new();
    for c in &pages {
        let cid = doc.add(stream_obj("/Filter /FlateDecode", &zlib(c.as_bytes())));
        let pid = doc.add(
            format!("<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {PAGE_W} {PAGE_H}] /Resources << /Font << {res}>> >> /Contents {cid} 0 R >>")
                .into_bytes(),
        );
        let _ = write!(kids, "{pid} 0 R ");
    }
    doc.set(pages_id, format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).into_bytes());
    let root = doc.add(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    Ok(doc.finish(root))
}

/* ------------------------------------------------------------------ DOCX */

fn is(n: &roxmltree::Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

fn val<'a>(n: &roxmltree::Node<'a, '_>) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == "val").map(|a| a.value())
}

fn docx_paras(path: &Path) -> io::Result<Vec<Para>> {
    let file = fs::File::open(path)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| invalid("Tohle není platný soubor .docx"))?;
    let mut xml = String::new();
    zip.by_name("word/document.xml")
        .map_err(|_| invalid("V souboru chybí word/document.xml (není to .docx?)"))?
        .take(DOCX_MAX * 2)
        .read_to_string(&mut xml)?;
    let doc = roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .map_err(bad)?;
    let body = doc
        .descendants()
        .find(|n| is(n, "body"))
        .ok_or_else(|| invalid("Dokument nemá žádný obsah"))?;
    let mut out = Vec::new();
    docx_blocks(body, &mut out);
    Ok(out)
}

fn docx_blocks(parent: roxmltree::Node, out: &mut Vec<Para>) {
    for n in parent.children().filter(|n| n.is_element()) {
        match n.tag_name().name() {
            "p" => out.push(docx_para(n)),
            "tbl" => {
                for tr in n.children().filter(|c| is(c, "tr")) {
                    let cells: Vec<String> = tr
                        .children()
                        .filter(|c| is(c, "tc"))
                        .map(|tc| {
                            tc.descendants()
                                .filter(|d| is(d, "p"))
                                .map(|p| docx_para(p).spans.into_iter().map(|s| s.1).collect::<String>())
                                .filter(|t| !t.trim().is_empty())
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                        .collect();
                    let mut p = Para::plain(cells.join("  |  "), 10.5);
                    p.after = 2.0;
                    out.push(p);
                }
            }
            "sdt" | "sdtContent" | "customXml" | "ins" => docx_blocks(n, out),
            _ => {}
        }
    }
}

fn docx_para(p: roxmltree::Node) -> Para {
    let mut para = Para { spans: Vec::new(), size: 11.0, indent: 0.0, before: 0.0, after: 6.0, page_break_after: false };
    let mut heading = false;
    let mut bullet = false;
    if let Some(ppr) = p.children().find(|n| is(n, "pPr")) {
        for c in ppr.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "pStyle" => {
                    let s = val(&c).unwrap_or("").to_lowercase();
                    let level = s
                        .chars()
                        .rev()
                        .find(|ch| ch.is_ascii_digit())
                        .and_then(|d| d.to_digit(10))
                        .unwrap_or(1) as usize;
                    if s.starts_with("heading") || s.starts_with("nadpis") {
                        heading = true;
                        para.size = [18.0, 15.0, 13.0, 12.0][level.clamp(1, 4) - 1];
                    } else if s == "title" || s.starts_with("název") || s == "nzev" {
                        heading = true;
                        para.size = 22.0;
                    }
                    if heading {
                        para.before = 10.0;
                        para.after = 4.0;
                    }
                }
                "numPr" => bullet = true,
                _ => {}
            }
        }
    }
    if bullet {
        para.indent = 18.0;
        para.after = 2.0;
        para.spans.push((false, "• ".into()));
    }
    for r in p.descendants().filter(|n| is(n, "r")) {
        let bold = heading
            || r.children()
                .find(|c| is(c, "rPr"))
                .map(|rpr| {
                    rpr.children()
                        .any(|c| is(&c, "b") && !matches!(val(&c), Some("0") | Some("false") | Some("off")))
                })
                .unwrap_or(false);
        let mut text = String::new();
        for c in r.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "t" => text.push_str(c.text().unwrap_or("")),
                "tab" => text.push_str("    "),
                "br" => {
                    if c.attributes().any(|a| a.name() == "type" && a.value() == "page") {
                        para.page_break_after = true;
                    } else {
                        text.push('\n');
                    }
                }
                "cr" => text.push('\n'),
                "noBreakHyphen" => text.push('-'),
                _ => {}
            }
        }
        if !text.is_empty() {
            para.spans.push((bold, text));
        }
    }
    para
}

/* ------------------------------------------------------------ LibreOffice */

#[cfg(target_os = "android")]
fn soffice() -> Option<PathBuf> {
    None
}

/// Najde LibreOffice (jen desktop). Jeho pritomnost = verne prevody Wordu a dalsich formatu.
#[cfg(not(target_os = "android"))]
fn soffice() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(pf) = std::env::var(var) {
            cands.push(Path::new(&pf).join("LibreOffice").join("program").join("soffice.exe"));
        }
    }
    cands.push("/Applications/LibreOffice.app/Contents/MacOS/soffice".into());
    cands.push("/usr/bin/soffice".into());
    cands.push("/usr/local/bin/soffice".into());
    cands.push("/usr/bin/libreoffice".into());
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            cands.push(dir.join("soffice.exe"));
            cands.push(dir.join("soffice"));
        }
    }
    cands.into_iter().find(|p| p.is_file())
}

#[cfg(target_os = "android")]
fn soffice_to_pdf(_lo: &Path, _src: &Path) -> io::Result<Vec<u8>> {
    Err(invalid("LibreOffice na Androidu není"))
}

#[cfg(not(target_os = "android"))]
fn soffice_to_pdf(lo: &Path, src: &Path) -> io::Result<Vec<u8>> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("fm-convert-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&tmp)?;
    let result = (|| {
        // samostatny profil, aby to nekolidovalo s uz bezicim LibreOffice
        let profile = format!("-env:UserInstallation=file:///{}", tmp.join("profile").to_string_lossy().replace('\\', "/").trim_start_matches('/'));
        let mut cmd = Command::new(lo);
        cmd.arg(&profile)
            .args(["--headless", "--norestore", "--convert-to", "pdf", "--outdir"])
            .arg(&tmp)
            .arg(src)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn()?;
        let start = Instant::now();
        loop {
            if let Some(st) = child.try_wait()? {
                if !st.success() {
                    return Err(invalid("proces skončil chybou"));
                }
                break;
            }
            if start.elapsed() > Duration::from_secs(180) {
                let _ = child.kill();
                return Err(invalid("vypršel čas"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let stem = src.file_stem().and_then(|s| s.to_str()).unwrap_or("soubor");
        fs::read(tmp.join(format!("{stem}.pdf")))
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(dir: &Path, name: &str, alpha: bool) -> PathBuf {
        let p = dir.join(name);
        if alpha {
            image::RgbaImage::from_fn(40, 20, |x, y| image::Rgba([x as u8 * 6, y as u8 * 12, 90, 128])).save(&p).unwrap();
        } else {
            image::RgbImage::from_fn(40, 20, |x, y| Rgb([x as u8 * 6, y as u8 * 12, 90])).save(&p).unwrap();
        }
        p
    }

    #[test]
    fn nabidka_podle_pripony() {
        let ids = |e: &str| convert_options(e).into_iter().map(|o| o.id).collect::<Vec<_>>();
        assert_eq!(ids("JPG"), ["png", "webp", "bmp", "pdf", "svg"]);
        assert_eq!(ids("png"), ["jpg", "webp", "bmp", "pdf", "svg"]);
        assert_eq!(ids("docx"), ["pdf"]);
        assert!(ids("exe").is_empty());
    }

    #[test]
    fn obrazky_mezi_formaty() {
        let t = tempfile::tempdir().unwrap();
        for alpha in [false, true] {
            let src = png(t.path(), &format!("a{alpha}.png"), alpha);
            for target in ["jpg", "webp", "bmp", "svg", "pdf"] {
                let r = convert_file(&src, target).unwrap();
                let b = fs::read(&r.path).unwrap();
                assert!(!b.is_empty(), "{target}");
                match target {
                    "jpg" => assert_eq!(&b[..2], &[0xFF, 0xD8]),
                    "webp" => assert_eq!(&b[..4], b"RIFF"),
                    "bmp" => assert_eq!(&b[..2], b"BM"),
                    "svg" => assert!(String::from_utf8(b).unwrap().contains("base64,")),
                    _ => {
                        assert_eq!(&b[..5], b"%PDF-");
                        assert!(b.ends_with(b"%%EOF\n"));
                    }
                }
            }
        }
        // puvodni soubor zustane, vysledek se nepodepise pres existujici
        let again = convert_file(t.path().join("afalse.png"), "jpg").unwrap();
        assert!(again.path.file_name().unwrap().to_string_lossy().contains("(1)"));
    }

    #[test]
    fn base64_znamy_vystup() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
    }

    fn make_docx(path: &Path, body: &str) {
        let f = fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        z.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
        write!(
            z,
            "<?xml version=\"1.0\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>"
        )
        .unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn docx_text_nadpisy_tabulka() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("d.docx");
        make_docx(
            &p,
            "<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Nadpis</w:t></w:r></w:p>\
             <w:p><w:r><w:t xml:space=\"preserve\">Ahoj </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>světe</w:t></w:r></w:p>\
             <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
        );
        let paras = docx_paras(&p).unwrap();
        assert_eq!(paras.len(), 3);
        assert!(paras[0].spans[0].0 && paras[0].size > 11.0);
        assert_eq!(paras[1].spans, vec![(false, "Ahoj ".to_string()), (true, "světe".to_string())]);
        assert_eq!(paras[2].spans[0].1, "A  |  B");
    }

    #[test]
    fn docx_a_text_do_pdf() {
        if load_fonts().is_err() {
            return; // na stroji bez fontu nejde PDF s textem udelat
        }
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("d.docx");
        make_docx(&d, "<w:p><w:r><w:t>Příliš žluťoučký kůň</w:t></w:r></w:p>");
        // LibreOffice (kdyz je) by dal jiny, ale taky platny vystup
        let r = convert_file(&d, "pdf").unwrap();
        assert_eq!(&fs::read(r.path).unwrap()[..5], b"%PDF-");

        let txt = t.path().join("t.txt");
        let long: String = (0..400).map(|i| format!("řádek {i} s diakritikou ěščř\n")).collect();
        fs::write(&txt, long).unwrap();
        let r = convert_file(&txt, "pdf").unwrap();
        let b = fs::read(r.path).unwrap();
        assert!(b.starts_with(b"%PDF-") && b.ends_with(b"%%EOF\n"));
        assert!(String::from_utf8_lossy(&b).matches("/Type /Page ").count() > 1, "vic stranek");
    }

    #[test]
    fn spatne_vstupy() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("x.docx");
        fs::write(&p, b"neni zip").unwrap();
        assert!(convert_file(&p, "pdf").is_err() || soffice().is_some());
        assert!(convert_file(&p, "png").is_err());
        assert!(convert_file(t.path(), "pdf").is_err());
    }
}
