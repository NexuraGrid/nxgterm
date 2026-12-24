//! System monospace font discovery, per-glyph fallback faces and a glyph
//! rasterization cache.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use fontdb::{Database, Family, Query, Source, Weight};
use nxg_core::Flags;

use crate::builtin;
use crate::emoji::{ColorGlyph, EmojiFace, Room};
use crate::paint::CellSize;

/// Default font size in pixels.
pub const DEFAULT_PX: f32 = 16.0;

/// Families tried after the generic `monospace` alias, in order.
const FALLBACK_FAMILIES: &[&str] = &[
    "DejaVu Sans Mono",
    "Cascadia Mono",
    "Consolas",
    "Menlo",
    "SF Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "Courier New",
];

/// Fallback families tried after the configured ones, in order, when
/// installed. Any other Nerd Font goes after the `Symbols` ones. The
/// Linux symbol fonts come first, then the ones bundled with Windows and
/// macOS, so each platform finds symbols like `⏵` without configuration.
const DEFAULT_FALLBACKS: &[&str] = &[
    "Symbols Nerd Font Mono",
    "Symbols Nerd Font",
    "Noto Sans Symbols 2",
    "Noto Sans Symbols",
    "DejaVu Sans",
    "Segoe UI Symbol",
    "Apple Symbols",
    "Segoe UI Emoji",
];

/// Color emoji families, in order; those in the configured fallbacks with
/// "emoji" in their name go before.
const EMOJI_FAMILIES: &[&str] = &[
    "Noto Color Emoji",
    "Segoe UI Emoji",
    "Apple Color Emoji",
    "Twemoji",
    "Twitter Color Emoji",
];

/// Where any installed Nerd Font goes in [`DEFAULT_FALLBACKS`].
const NERD_FONT_SLOT: usize = 2;

#[derive(Debug)]
pub enum FontError {
    /// No monospace font was found on the system.
    NotFound,
    /// The font file could not be parsed.
    Invalid(&'static str),
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("no monospace font found on this system"),
            Self::Invalid(reason) => write!(f, "invalid font: {reason}"),
        }
    }
}

impl std::error::Error for FontError {}

/// A rasterized glyph: coverage bitmap plus its offset from the pen origin.
#[derive(Debug, Clone)]
pub struct Glyph {
    pub xmin: i32,
    /// Bitmap bottom relative to the baseline (negative below it).
    pub ymin: i32,
    pub width: usize,
    pub height: usize,
    pub coverage: Vec<u8>,
}

impl Glyph {
    /// The glyph leaning right by [`SLANT`], around `pivot` pixels above the
    /// baseline so that it stays about centered in its cell.
    fn slanted(self, pivot: f32) -> Self {
        if self.width == 0 || self.height == 0 {
            return self;
        }
        // How far right the row `y` from the top goes.
        let top = self.ymin as f32 + self.height as f32 - 0.5;
        let shift = |y: usize| (top - y as f32 - pivot) * SLANT;
        let left = shift(self.height - 1).floor();
        let width = self.width + (shift(0) - left).ceil() as usize + 1;
        let mut coverage = vec![0; width * self.height];
        let rows = self.coverage.chunks_exact(self.width);
        for (y, (from, to)) in rows.zip(coverage.chunks_exact_mut(width)).enumerate() {
            let shift = shift(y) - left;
            let whole = shift as usize;
            let part = shift.fract();
            // Each pixel is spread over the two it now lies on.
            for (x, &alpha) in from.iter().enumerate() {
                let moved = (f32::from(alpha) * part).round() as u8;
                to[x + whole] += alpha - moved;
                to[x + whole + 1] += moved;
            }
        }
        Self {
            xmin: self.xmin + left as i32,
            width,
            coverage,
            ..self
        }
    }
}

/// Pixels to the right per pixel up in slanted text, for families without
/// an italic face: about 11 degrees.
const SLANT: f32 = 0.2;

/// Which face of the family draws a glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Face {
    pub bold: bool,
    pub italic: bool,
}

impl Face {
    pub const REGULAR: Self = Self {
        bold: false,
        italic: false,
    };
    pub const BOLD: Self = Self {
        bold: true,
        italic: false,
    };
    pub const ITALIC: Self = Self {
        bold: false,
        italic: true,
    };
}

impl From<Flags> for Face {
    fn from(flags: Flags) -> Self {
        Self {
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
        }
    }
}

/// The italic faces of a family, parsed when first used: most sessions show
/// little italic text or none.
#[derive(Debug, Clone, Default)]
struct Italics {
    regular: Option<Arc<FallbackFace>>,
    bold: Option<Arc<FallbackFace>>,
}

/// Font coverage bitmaps kept per [`Font`] before its cache is cleared
/// and refilled (the CPU renderer redraws from it; the GPU one copies
/// glyphs into its atlas once).
const GLYPH_CACHE_BYTES: usize = 4 << 20;

/// Raw font file bytes plus the collection index of the face.
type FaceData = (Arc<[u8]>, u32);

/// The regular and bold faces of a family, parsed at one pixel size.
///
/// fontdue parses every outline of a face up front (several MiB for a
/// monospace face), so each size is parsed once and shared by all the
/// [`Font`]s at that size, and their clones.
struct Primary {
    regular: fontdue::Font,
    bold: Option<fontdue::Font>,
}

impl Primary {
    /// Parses `regular` and `bold` (dropped if it fails) at `px`.
    fn parse(
        regular: &[u8],
        index: u32,
        bold: Option<(&[u8], u32)>,
        px: f32,
    ) -> Result<Self, FontError> {
        let parse = |data: &[u8], index: u32| {
            let settings = fontdue::FontSettings {
                collection_index: index,
                scale: px,
                ..fontdue::FontSettings::default()
            };
            fontdue::Font::from_bytes(data, settings).map_err(FontError::Invalid)
        };
        Ok(Self {
            regular: parse(regular, index)?,
            bold: bold.and_then(|(data, index)| parse(data, index).ok()),
        })
    }
}

/// A pixel size (as bits) and the primary faces parsed for it.
type Parsed = (u32, Weak<Primary>);

/// Where a fallback face is read from when first needed.
#[derive(Clone)]
enum FaceSource {
    File(PathBuf),
    Data(Arc<dyn AsRef<[u8]> + Send + Sync>),
}

/// A fallback face, parsed when a glyph it has is first needed and then
/// shared by every [`Font`] of the family. Big symbol and emoji faces
/// (Segoe UI Symbol and Emoji take tens of MiB once parsed) so cost
/// nothing until a char only they have shows up: before parsing, the
/// chars the face maps are read from its `cmap` table alone (see
/// [`Coverage`]), so a char no fallback has parses none of them. A face
/// that cannot be read or parsed is remembered as missing.
pub struct FallbackFace {
    source: FaceSource,
    index: u32,
    coverage: OnceLock<Option<Coverage>>,
    face: OnceLock<Option<fontdue::Font>>,
}

impl fmt::Debug for FallbackFace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FallbackFace")
            .field("index", &self.index)
            .field("parsed", &self.is_parsed())
            .field("failed", &self.failed())
            .finish_non_exhaustive()
    }
}

impl FallbackFace {
    /// A face read from `data` when first needed.
    pub fn from_bytes(data: Vec<u8>, index: u32) -> Self {
        Self::new(FaceSource::Data(Arc::new(data)), index)
    }

    fn new(source: FaceSource, index: u32) -> Self {
        Self {
            source,
            index,
            coverage: OnceLock::new(),
            face: OnceLock::new(),
        }
    }

    /// The parsed face if it maps `ch`, checked from its cmap before it
    /// is parsed, or `None`.
    fn get_for(&self, ch: char) -> Option<&fontdue::Font> {
        let coverage = self
            .coverage
            .get_or_init(|| Coverage::read(&self.source, self.index));
        coverage
            .as_ref()
            .filter(|coverage| coverage.contains(ch))
            .and_then(|_| self.get())
    }

    /// The parsed face, or `None` when it cannot be read or parsed.
    fn get(&self) -> Option<&fontdue::Font> {
        self.face
            .get_or_init(|| {
                let parse = |data: &[u8]| parse_face(data, self.index).ok();
                match &self.source {
                    FaceSource::File(path) => fs::read(path).ok().and_then(|data| parse(&data)),
                    FaceSource::Data(data) => parse((**data).as_ref()),
                }
            })
            .as_ref()
    }

    /// Whether the face was parsed.
    pub fn is_parsed(&self) -> bool {
        matches!(self.face.get(), Some(Some(_)))
    }

    /// Whether reading or parsing the face (or its cmap) failed.
    pub fn failed(&self) -> bool {
        matches!(self.coverage.get(), Some(None)) || matches!(self.face.get(), Some(None))
    }
}

/// The chars a face maps to a glyph, as sorted, disjoint inclusive
/// ranges: the same chars fontdue maps (every cmap subtable, glyph 0
/// left out), a few KiB even for emoji faces.
struct Coverage(Box<[(u32, u32)]>);

impl Coverage {
    /// The coverage of face `index` of `source`, reading only the font
    /// header, its table directory and its cmap table, or `None` when
    /// they cannot be read.
    fn read(source: &FaceSource, index: u32) -> Option<Self> {
        let cmap = match source {
            FaceSource::Data(data) => {
                let data = (**data).as_ref();
                cmap_table(index, data.len() as u64, |offset, len| {
                    let start = usize::try_from(offset).ok()?;
                    data.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
                })
            }
            FaceSource::File(path) => {
                let mut file = File::open(path).ok()?;
                let size = file.metadata().ok()?.len();
                cmap_table(index, size, |offset, len| {
                    let mut buf = vec![0; len];
                    file.seek(SeekFrom::Start(offset)).ok()?;
                    file.read_exact(&mut buf).ok()?;
                    Some(buf)
                })
            }
        }?;
        Self::from_cmap(&cmap)
    }

    fn from_cmap(data: &[u8]) -> Option<Self> {
        let table = ttf_parser::cmap::Table::parse(data)?;
        let mut chars = Vec::new();
        for subtable in table.subtables {
            subtable.codepoints(|cp| {
                if subtable.glyph_index(cp).is_some_and(|glyph| glyph.0 != 0)
                    && char::from_u32(cp).is_some()
                {
                    chars.push(cp);
                }
            });
        }
        chars.sort_unstable();
        chars.dedup();
        let mut ranges: Vec<(u32, u32)> = Vec::new();
        for cp in chars {
            match ranges.last_mut() {
                Some((_, end)) if *end + 1 == cp => *end = cp,
                _ => ranges.push((cp, cp)),
            }
        }
        Some(Self(ranges.into()))
    }

    fn contains(&self, ch: char) -> bool {
        let cp = u32::from(ch);
        let after = self.0.partition_point(|&(start, _)| start <= cp);
        after > 0 && self.0[after - 1].1 >= cp
    }
}

/// The largest cmap table read; real ones are far smaller (a few hundred
/// KiB even for CJK and emoji faces).
const MAX_CMAP: u64 = 16 * 1024 * 1024;

/// The bytes of the cmap table of face `index` in an OpenType font or
/// collection `size` bytes long, through `read(offset, len)`. Every range
/// is checked against `size` (and the cmap against [`MAX_CMAP`]) before it
/// is read, so a corrupt directory never makes a huge buffer.
fn cmap_table(
    index: u32,
    size: u64,
    mut read: impl FnMut(u64, usize) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let mut read = |offset: u64, len: usize| {
        let end = offset.checked_add(u64::try_from(len).ok()?)?;
        if end > size {
            return None;
        }
        read(offset, len)
    };
    let be32 = |b: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
    };
    let header = read(0, 12)?;
    let base = if header.starts_with(b"ttcf") {
        let count = be32(&header, 8)?;
        if index >= count {
            return None;
        }
        let at = read(12 + 4 * u64::from(index), 4)?;
        u64::from(be32(&at, 0)?)
    } else if index == 0 {
        0
    } else {
        return None;
    };
    let offsets = read(base, 12)?;
    let tables = usize::from(u16::from_be_bytes(offsets.get(4..6)?.try_into().ok()?));
    let records = read(base + 12, tables * 16)?;
    let record = records
        .chunks_exact(16)
        .find(|record| record.starts_with(b"cmap"))?;
    let (offset, len) = (be32(record, 8)?, be32(record, 12)?);
    if u64::from(len) > MAX_CMAP {
        return None;
    }
    read(u64::from(offset), usize::try_from(len).ok()?)
}

/// The font files of one family (regular and, if any, bold) plus the
/// fallback faces searched for glyphs that family lacks, loaded once so
/// [`FontFaces::font`] can build a [`Font`] at any size cheaply, e.g. when
/// the display scale or the font size changes.
#[derive(Clone)]
pub struct FontFaces {
    family: String,
    /// The requested family that was found, as requested.
    requested: Option<String>,
    regular: FaceData,
    bold: Option<FaceData>,
    italics: Italics,
    emoji: Option<Arc<EmojiFace>>,
    fallback_families: Vec<String>,
    /// Parsed on first use: fontdue rasterizes a face at any size.
    fallbacks: Arc<[FallbackFace]>,
    /// The primary faces parsed per pixel size (as bits), while a font
    /// of that size lives.
    parsed: Arc<Mutex<Vec<Parsed>>>,
}

impl fmt::Debug for FontFaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontFaces")
            .field("family", &self.family)
            .field("requested", &self.requested)
            .field("bold", &self.bold.is_some())
            .field("italics", &self.italics)
            .field("emoji", &self.emoji.is_some())
            .field("fallbacks", &self.fallback_families)
            .finish_non_exhaustive()
    }
}

impl FontFaces {
    /// Uses the first of the `families` found among the system fonts (see
    /// [`first_available`]), falling back to the system monospace font and
    /// then a list of common monospace families. The bold face comes from
    /// the same family as the regular one, or is absent (bold text then
    /// uses the regular face). So do the italic ones; without them italic
    /// text is the upright face, slanted.
    ///
    /// Glyphs missing from that family are looked up in the installed
    /// `fallback` families, then in the installed built-in ones (see
    /// [`fallback_order`]); missing families are skipped.
    pub fn system(families: &[String], fallback: &[String]) -> Result<Self, FontError> {
        let mut db = Database::new();
        db.load_system_fonts();
        // The generic alias comes from fontconfig on Linux; elsewhere fontdb
        // defaults it to Courier New, so prefer the platform's usual font.
        if cfg!(windows) {
            db.set_monospace_family("Consolas");
        } else if cfg!(target_os = "macos") {
            db.set_monospace_family("Menlo");
        }
        let query = |families: &[Family<'_>], weight| {
            db.query(&Query {
                families,
                weight,
                ..Query::default()
            })
        };
        let requested = first_available(families, |name| {
            query(&[Family::Name(name)], Weight::NORMAL).is_some()
        });
        let families = family_order(requested);
        let load = |id| db.with_face_data(id, |data, index| (Arc::<[u8]>::from(data), index));
        let regular_id = query(&families, Weight::NORMAL).ok_or(FontError::NotFound)?;
        let regular = load(regular_id).ok_or(FontError::NotFound)?;
        let name = db
            .face(regular_id)
            .and_then(|face| face.families.first())
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let bold = query(&[Family::Name(&name)], Weight::BOLD)
            .filter(|&id| id != regular_id)
            .and_then(load);
        // Read and parsed on first use (see [`FallbackFace`]).
        let lazy = |id| {
            let (source, index) = db.face_source(id)?;
            let source = match source {
                Source::Binary(data) => FaceSource::Data(data),
                Source::File(path) | Source::SharedFile(path, _) => FaceSource::File(path),
            };
            Some(FallbackFace::new(source, index))
        };
        let italic = |weight| {
            let id = db.query(&Query {
                families: &[Family::Name(&name)],
                weight,
                style: fontdb::Style::Italic,
                ..Query::default()
            })?;
            // The query settles for an upright face, or another weight.
            let face = db.face(id)?;
            let heavy = |weight: Weight| weight >= Weight::SEMIBOLD;
            let fits = face.style != fontdb::Style::Normal && heavy(face.weight) == heavy(weight);
            fits.then(|| lazy(id).map(Arc::new)).flatten()
        };
        let italics = Italics {
            regular: italic(Weight::NORMAL),
            bold: italic(Weight::BOLD),
        };
        let mut installed: Vec<String> = db
            .faces()
            .filter_map(|face| face.families.first())
            .map(|(name, _)| name.clone())
            .collect();
        installed.sort_unstable();
        installed.dedup();
        let emoji = emoji_order(fallback).find_map(|name| {
            let id = query(&[Family::Name(name)], Weight::NORMAL)?;
            Some(Arc::new(EmojiFace::new(db.face(id)?.clone())))
        });
        let mut seen = vec![regular_id];
        let mut fallback_families = Vec::new();
        let mut fallbacks = Vec::new();
        for candidate in fallback_order(fallback, &installed) {
            let Some(id) = query(&[Family::Name(&candidate)], Weight::NORMAL) else {
                continue;
            };
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            if let Some(face) = lazy(id) {
                fallback_families.push(candidate);
                fallbacks.push(face);
            }
        }
        Ok(Self {
            family: name,
            requested: requested.map(str::to_owned),
            regular,
            bold,
            italics,
            emoji,
            fallback_families,
            fallbacks: fallbacks.into(),
            parsed: Arc::default(),
        })
    }

    /// Faces from font file bytes: `regular`, `bold` and `fallbacks`, in
    /// lookup order.
    #[cfg(test)]
    fn from_bytes(regular: Vec<u8>, bold: Option<Vec<u8>>, fallbacks: Vec<FallbackFace>) -> Self {
        Self {
            family: "Test".into(),
            requested: None,
            regular: (regular.into(), 0),
            bold: bold.map(|data| (data.into(), 0)),
            italics: Italics::default(),
            emoji: None,
            fallback_families: Vec::new(),
            fallbacks: fallbacks.into(),
            parsed: Arc::default(),
        }
    }

    /// The fallback families found, in lookup order. They are parsed on
    /// first use; one that fails then is skipped.
    pub fn fallback_families(&self) -> &[String] {
        &self.fallback_families
    }

    /// The family actually found, e.g. to report a missing requested one.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The requested family in use (trimmed, as requested), or `None` when
    /// none was found and the system monospace font is used instead.
    pub fn requested_family(&self) -> Option<&str> {
        self.requested.as_deref()
    }

    /// Whether this is the family called `name` (case-insensitive).
    pub fn is_family(&self, name: &str) -> bool {
        self.family.eq_ignore_ascii_case(name.trim())
    }

    /// The faces rasterized at `px` pixels. Fonts of one size share the
    /// faces parsed for the first of them while any of them lives; the
    /// fallback faces are shared by every size.
    pub fn font(&self, px: f32) -> Result<Font, FontError> {
        let mut parsed = self.parsed.lock().unwrap_or_else(PoisonError::into_inner);
        parsed.retain(|(_, primary)| primary.strong_count() > 0);
        let key = px.to_bits();
        let shared = parsed
            .iter()
            .find(|(size, _)| *size == key)
            .and_then(|(_, primary)| primary.upgrade());
        let primary = match shared {
            Some(primary) => primary,
            None => {
                let (regular, index) = &self.regular;
                let bold = self.bold.as_ref().map(|(data, index)| (&**data, *index));
                let primary = Arc::new(Primary::parse(regular, *index, bold, px)?);
                parsed.push((key, Arc::downgrade(&primary)));
                primary
            }
        };
        let mut font = Font::with_primary(primary, px)?.with_fallbacks(self.fallbacks.clone());
        font.italics = self.italics.clone();
        font.emoji = self.emoji.clone();
        Ok(font)
    }
}

/// Families that may have color emoji, in order.
fn emoji_order(configured: &[String]) -> impl Iterator<Item = &str> {
    let configured = configured.iter().map(|name| name.trim());
    configured
        .filter(|name| name.to_lowercase().contains("emoji"))
        .chain(EMOJI_FAMILIES.iter().copied())
}

/// Fallback families to load, in order: the `configured` names, then
/// [`DEFAULT_FALLBACKS`] with one other Nerd Font (see [`nerd_font`]),
/// keeping only `installed` families (matched case-insensitively and
/// returned as installed) and each family once.
fn fallback_order(configured: &[String], installed: &[String]) -> Vec<String> {
    let find = |name: &str| {
        installed
            .iter()
            .find(|family| family.eq_ignore_ascii_case(name.trim()))
    };
    let defaults = DEFAULT_FALLBACKS.iter().copied().map(find);
    let (before, after) = (
        defaults.clone().take(NERD_FONT_SLOT),
        defaults.skip(NERD_FONT_SLOT),
    );
    let mut order: Vec<String> = Vec::new();
    let candidates = configured
        .iter()
        .map(|name| find(name))
        .chain(before)
        .chain([nerd_font(installed)])
        .chain(after);
    for family in candidates.flatten() {
        if !order.contains(family) {
            order.push(family.clone());
        }
    }
    order
}

/// One installed Nerd Font, chosen deterministically: monospaced
/// (`Mono`) first, proportional (`Propo`) last, then by name.
fn nerd_font(installed: &[String]) -> Option<&String> {
    let rank = |name: &str| {
        if name.ends_with("Mono") {
            0
        } else if name.ends_with("Propo") {
            2
        } else {
            1
        }
    };
    installed
        .iter()
        .filter(|name| name.contains("Nerd Font"))
        .min_by_key(|name| (rank(name), name.as_str()))
}

/// Parses a fallback face; it can be rasterized at any size.
fn parse_face(data: &[u8], index: u32) -> Result<fontdue::Font, FontError> {
    let settings = fontdue::FontSettings {
        collection_index: index,
        scale: DEFAULT_PX,
        ..fontdue::FontSettings::default()
    };
    fontdue::Font::from_bytes(data, settings).map_err(FontError::Invalid)
}

/// The first of `requested` (trimmed, blank ones skipped) for which
/// `available` holds, e.g. the first installed family of a configured list.
fn first_available(requested: &[String], available: impl Fn(&str) -> bool) -> Option<&str> {
    requested
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .find(|name| available(name))
}

/// Families to query, in order: `requested` (if any), the generic
/// monospace alias, then [`FALLBACK_FAMILIES`].
fn family_order(requested: Option<&str>) -> Vec<Family<'_>> {
    let requested = requested.map(str::trim).filter(|name| !name.is_empty());
    requested
        .map(Family::Name)
        .into_iter()
        .chain([Family::Monospace])
        .chain(FALLBACK_FAMILIES.iter().map(|name| Family::Name(name)))
        .collect()
}

/// A monospace font at a fixed pixel size with cached glyphs. Glyphs
/// missing from it come from fallback faces, fitted into its cells.
///
/// The parsed faces are shared: a clone is cheap and starts with an
/// empty glyph cache.
pub struct Font {
    primary: Arc<Primary>,
    italics: Italics,
    emoji: Option<Arc<EmojiFace>>,
    fallbacks: Arc<[FallbackFace]>,
    px: f32,
    cell: CellSize,
    /// Distance from the cell top to the baseline in pixels.
    baseline: i32,
    /// Draw box drawing, block, sextant and powerline chars with
    /// [`builtin`] instead of the faces.
    builtin: bool,
    cache: HashMap<(char, Face, bool), Glyph>,
    /// Color glyphs by char and whether it is wide; `None` for chars that
    /// have none.
    emoji_cache: HashMap<(char, bool), Option<ColorGlyph>>,
    /// Bytes in both caches.
    cache_bytes: usize,
    /// They are cleared before they would pass this many bytes.
    cache_budget: usize,
}

impl Clone for Font {
    fn clone(&self) -> Self {
        Self {
            primary: Arc::clone(&self.primary),
            italics: self.italics.clone(),
            emoji: self.emoji.clone(),
            fallbacks: Arc::clone(&self.fallbacks),
            px: self.px,
            cell: self.cell,
            baseline: self.baseline,
            builtin: self.builtin,
            cache: HashMap::new(),
            emoji_cache: HashMap::new(),
            cache_bytes: 0,
            cache_budget: self.cache_budget,
        }
    }
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("px", &self.px)
            .field("cell", &self.cell)
            .finish_non_exhaustive()
    }
}

impl Font {
    /// The system monospace font (see [`FontFaces::system`]) at `px`.
    pub fn system(px: f32) -> Result<Self, FontError> {
        FontFaces::system(&[], &[])?.font(px)
    }

    /// Builds a font from raw font file bytes and a collection index.
    pub fn from_bytes(
        regular: Vec<u8>,
        index: u32,
        bold: Option<(Vec<u8>, u32)>,
        px: f32,
    ) -> Result<Self, FontError> {
        let bold = bold.as_ref().map(|(data, index)| (data.as_slice(), *index));
        Self::with_primary(Arc::new(Primary::parse(&regular, index, bold, px)?), px)
    }

    /// A font drawing with `primary`, parsed at `px`.
    fn with_primary(primary: Arc<Primary>, px: f32) -> Result<Self, FontError> {
        let line = primary
            .regular
            .horizontal_line_metrics(px)
            .ok_or(FontError::Invalid("missing horizontal metrics"))?;
        let advance = primary.regular.metrics('M', px).advance_width;
        let cell = CellSize {
            width: (advance.round() as u32).max(1),
            height: (line.new_line_size.ceil() as u32).max(1),
        };
        Ok(Self {
            primary,
            italics: Italics::default(),
            emoji: None,
            fallbacks: Arc::new([]),
            px,
            cell,
            baseline: line.ascent.ceil() as i32,
            builtin: true,
            cache: HashMap::new(),
            emoji_cache: HashMap::new(),
            cache_bytes: 0,
            cache_budget: GLYPH_CACHE_BYTES,
        })
    }

    /// Whether `other` draws with the same parsed faces as this font.
    pub fn shares_faces(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.primary, &other.primary)
    }

    fn clear_cache(&mut self) {
        self.cache.clear();
        self.emoji_cache.clear();
        self.cache_bytes = 0;
    }

    pub fn cell_size(&self) -> CellSize {
        self.cell
    }

    pub fn baseline(&self) -> i32 {
        self.baseline
    }

    /// Whether box drawing, block, sextant and powerline chars are drawn
    /// built in, filling the cell exactly (the default), or taken from
    /// the faces like any other char.
    pub fn with_builtin_glyphs(mut self, on: bool) -> Self {
        self.builtin = on;
        self.clear_cache();
        self
    }

    /// Searches `fallbacks`, in order, for glyphs this font lacks.
    pub(crate) fn with_fallbacks(mut self, fallbacks: Arc<[FallbackFace]>) -> Self {
        self.fallbacks = fallbacks;
        self.clear_cache();
        self
    }

    /// The rasterized glyph for `ch`, from the bold and italic `face` when
    /// available. The first one that has `ch` draws it: italic, bold (when
    /// asked), regular, then the fallbacks. Letters and symbols of a family
    /// without that italic face are slanted; private use chars (icons) and
    /// fallback glyphs stay upright; a fallback glyph that rasterizes blank (e.g. a
    /// color-only emoji) is skipped. Without any, the primary face draws
    /// its missing-glyph box. A `wide` glyph (a double-width cell) is
    /// fitted into two cells. A zero-width char (a combining mark, see
    /// [`Font::mark`]) is centered in its base's cells instead. Box drawing,
    /// block, sextant and powerline chars are drawn by [`builtin`] to fill
    /// the cells exactly, unless turned off (see
    /// [`Font::with_builtin_glyphs`]); `face` does not change them. The
    /// result is cached per character; the cache is cleared before it
    /// would pass 4 MiB and refills as glyphs are drawn.
    pub fn glyph(&mut self, ch: char, face: Face, wide: bool) -> &Glyph {
        let face = if self.is_builtin(ch) {
            Face::REGULAR
        } else {
            face
        };
        let key = (ch, face, wide);
        if !self.cache.contains_key(&key) {
            let glyph = self.rasterize(ch, face, wide);
            let size = glyph.coverage.len();
            if self.cache_bytes + size > self.cache_budget {
                self.clear_cache();
            }
            self.cache_bytes += size;
            self.cache.insert(key, glyph);
        }
        &self.cache[&key]
    }

    /// `ch` in color, fitted into its one or two (`wide`) cells, or `None`
    /// when no color font has it. Cached like [`Font::glyph`].
    pub fn emoji(&mut self, ch: char, wide: bool) -> Option<&ColorGlyph> {
        let face = self.emoji.clone()?;
        let key = (ch, wide);
        if !self.emoji_cache.contains_key(&key) {
            let glyph = face.render(
                ch,
                Room {
                    size: CellSize {
                        width: self.cell.width * (1 + u32::from(wide)),
                        ..self.cell
                    },
                    baseline: self.baseline,
                    px: self.px,
                },
            );
            // An entry without a glyph takes some room too.
            let size = 32 + glyph.as_ref().map_or(0, |glyph| glyph.rgba.len());
            if self.cache_bytes + size > self.cache_budget {
                self.clear_cache();
            }
            self.cache_bytes += size;
            self.emoji_cache.insert(key, glyph);
        }
        self.emoji_cache[&key].as_ref()
    }

    /// This font with the color glyphs of `face`.
    #[cfg(test)]
    pub fn with_emoji(mut self, face: EmojiFace) -> Self {
        self.emoji = Some(Arc::new(face));
        self
    }

    fn is_builtin(&self, ch: char) -> bool {
        self.builtin && builtin::supports(ch)
    }

    fn rasterize(&self, ch: char, Face { bold, italic }: Face, wide: bool) -> Glyph {
        if self.is_builtin(ch)
            && let Some(coverage) = builtin::coverage(ch, self.cell, wide)
        {
            // Placed at baseline - ymin - height: the top of the cell.
            let height = self.cell.height as usize;
            return Glyph {
                xmin: 0,
                ymin: self.baseline - height as i32,
                width: coverage.len() / height.max(1),
                height,
                coverage,
            };
        }
        let primary = self.primary(bold);
        if nxg_core::cell::is_zero_width(ch) {
            return self.mark(ch, bold, 1 + u32::from(wide));
        }
        let italic_face = match bold {
            true => &self.italics.bold,
            false => &self.italics.regular,
        };
        let italic_face = italic_face.as_ref().filter(|face| italic && !face.failed());
        if let Some(face) = italic_face.and_then(|face| face.get_for(ch)) {
            return raster(face, ch, self.px, 0);
        }
        let has = |face: &fontdue::Font| face.lookup_glyph_index(ch) != 0;
        if let Some(face) = [primary, &self.primary.regular]
            .into_iter()
            .find(|face| has(face))
        {
            let glyph = raster(face, ch, self.px, 0);
            // A char that only the italic face lacks stays as it is.
            let slant = italic && italic_face.is_none_or(|face| face.failed());
            return if slant && !is_private(ch) {
                glyph.slanted(self.baseline as f32 / 3.0)
            } else {
                glyph
            };
        }
        self.fallbacks
            .iter()
            .filter_map(|face| face.get_for(ch))
            .filter(|face| has(face))
            .map(|face| self.fitted(face, ch, 1 + u32::from(wide)))
            .find(|glyph| glyph.coverage.iter().any(|&a| a > 0))
            .unwrap_or_else(|| raster(primary, ch, self.px, 0))
    }

    fn primary(&self, bold: bool) -> &fontdue::Font {
        match (&self.primary.bold, bold) {
            (Some(face), true) => face,
            _ => &self.primary.regular,
        }
    }

    /// The combining mark `ch`, drawn over a base char of `cells` cells:
    /// the inked glyph of the first face that has it (bold, regular, then
    /// the fallbacks), centered horizontally in the cells. Font bearings of
    /// marks are left out: they place the mark relative to the advance of
    /// a proportional base glyph, which a fitted or fallback base does not
    /// have. Invisible chars (joiners, variation selectors) and marks no
    /// face has draw nothing rather than a missing-glyph box.
    fn mark(&self, ch: char, bold: bool, cells: u32) -> Glyph {
        // Invisible chars parse no fallback face.
        let fallbacks = self.fallbacks.iter().take_while(|_| !is_invisible(ch));
        let faces = [self.primary(bold), &self.primary.regular]
            .into_iter()
            .chain(fallbacks.filter_map(|face| face.get_for(ch)));
        let mut glyph = faces
            .filter(|face| !is_invisible(ch) && face.lookup_glyph_index(ch) != 0)
            .map(|face| raster(face, ch, self.px, 0))
            .find(|glyph| glyph.coverage.iter().any(|&a| a > 0))
            .unwrap_or(Glyph {
                xmin: 0,
                ymin: 0,
                width: 0,
                height: 0,
                coverage: Vec::new(),
            });
        let box_width = (self.cell.width * cells) as i32;
        glyph.xmin = (box_width - glyph.width as i32) / 2;
        glyph
    }

    /// `ch` from the fallback `face`, scaled down to fit a box of `cells`
    /// cells when wider or taller than it and centered horizontally in it.
    fn fitted(&self, face: &fontdue::Font, ch: char, cells: u32) -> Glyph {
        let metrics = face.metrics(ch, self.px);
        let cell_w = (self.cell.width * cells) as f32;
        let cell_h = self.cell.height as f32;
        let mut scale = 1.0_f32;
        if metrics.advance_width > cell_w {
            scale = cell_w / metrics.advance_width;
        }
        if metrics.height as f32 * scale > cell_h {
            scale = cell_h / metrics.height as f32;
        }
        let advance = metrics.advance_width * scale;
        let shift = ((cell_w - advance) / 2.0).round() as i32;
        raster(face, ch, self.px * scale, shift)
    }
}

/// Default-ignorable zero-width chars, which have no ink of their own:
/// joiners, directional marks, variation selectors and tags.
fn is_invisible(ch: char) -> bool {
    matches!(ch,
        '\u{034f}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{fe00}'..='\u{fe0f}'
        | '\u{feff}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Private use chars: icons in patched fonts.
fn is_private(ch: char) -> bool {
    matches!(ch, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..)
}

/// `ch` from `face` at `px`, moved right by `shift` pixels.
fn raster(face: &fontdue::Font, ch: char, px: f32, shift: i32) -> Glyph {
    let (metrics, coverage) = face.rasterize(ch, px);
    Glyph {
        xmin: metrics.xmin + shift,
        ymin: metrics.ymin,
        width: metrics.width,
        height: metrics.height,
        coverage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_font;

    /// Font tests are skipped on machines without any monospace font.
    fn system_font() -> Option<Font> {
        Font::system(DEFAULT_PX).ok()
    }

    /// The mean column of the ink in the top and the bottom rows of `glyph`,
    /// from the pen.
    fn lean(glyph: &Glyph) -> (f32, f32) {
        let mean = |row: &[u8]| {
            let total: f32 = row.iter().map(|&a| f32::from(a)).sum();
            let at = row.iter().enumerate();
            let sum: f32 = at.map(|(x, &a)| x as f32 * f32::from(a)).sum();
            sum / total + glyph.xmin as f32
        };
        let rows: Vec<&[u8]> = glyph
            .coverage
            .chunks_exact(glyph.width)
            .filter(|row| row.iter().any(|&a| a > 0))
            .collect();
        (mean(rows[0]), mean(rows[rows.len() - 1]))
    }

    #[test]
    fn italic_text_is_slanted_without_an_italic_face() {
        const ICON: char = '\u{e0b9}';
        let regular = test_font::box_font(&['M', ICON], 600);
        let mut font = Font::from_bytes(regular, 0, None, 20.0)
            .unwrap()
            .with_builtin_glyphs(false);
        let upright = font.glyph('M', Face::REGULAR, false).clone();
        let slanted = font.glyph('M', Face::ITALIC, false).clone();
        let ((top, bottom), (at, _)) = (lean(&slanted), lean(&upright));
        assert!(top > at + 1.0 && bottom < at - 0.5, "{top} {at} {bottom}");
        assert_eq!(
            (slanted.ymin, slanted.height),
            (upright.ymin, upright.height)
        );
        let ink = |glyph: &Glyph| glyph.coverage.iter().map(|&a| u32::from(a)).sum::<u32>();
        assert_eq!(ink(&slanted), ink(&upright), "no ink is lost");
        let icon = font.glyph(ICON, Face::REGULAR, false).clone();
        assert_eq!(
            font.glyph(ICON, Face::ITALIC, false).coverage,
            icon.coverage
        );
    }

    #[test]
    fn italic_text_uses_the_italic_faces_that_have_the_char() {
        let regular = test_font::box_font(&['M', 'x'], 600);
        let bold = test_font::box_font(&['M', 'x'], 600);
        let mut font = Font::from_bytes(regular, 0, Some((bold, 0)), 20.0).unwrap();
        // Thinner than the others, and only with an M.
        let italic = test_font::ink_font(&['M'], 600, 250, 350);
        font.italics.regular = Some(Arc::new(FallbackFace::from_bytes(italic, 0)));
        let upright = font.glyph('M', Face::REGULAR, false).clone();
        assert!(!font.italics.regular.as_ref().unwrap().is_parsed(), "lazy");
        let italic = font.glyph('M', Face::ITALIC, false).clone();
        assert!(italic.width < upright.width);
        let x = font.glyph('x', Face::REGULAR, false).clone();
        let same = font.glyph('x', Face::ITALIC, false);
        assert_eq!(same.coverage, x.coverage, "not slanted beside real italics");
        let both = Face {
            bold: true,
            italic: true,
        };
        let (top, bottom) = lean(font.glyph('M', both, false));
        assert!(
            top > bottom + 1.0,
            "no bold italic face: the bold one leans"
        );
        // A broken face counts as none.
        font.italics.regular = Some(Arc::new(FallbackFace::from_bytes(vec![0; 9], 0)));
        font.clear_cache();
        let (top, bottom) = lean(font.glyph('M', Face::ITALIC, false));
        assert!(top > bottom + 1.0);
    }

    #[test]
    fn color_glyphs_are_cached_within_the_budget() {
        let regular = test_font::box_font(&['M'], 600);
        let mut font = Font::from_bytes(regular, 0, None, 20.0).unwrap();
        assert!(font.emoji('🙂', true).is_none(), "no emoji font");
        let face = test_font::layered_font('🙂', [1, 2, 3, 255]);
        let mut font = font.with_emoji(EmojiFace::from_bytes(face));
        assert_eq!(font.emoji('🙂', true).unwrap().width, 24);
        assert_eq!(font.emoji('🙂', false).unwrap().width, 12);
        assert!(font.emoji('日', true).is_none());
        assert_eq!(font.emoji_cache.len(), 3);
        font.cache_budget = font.cache_bytes;
        font.glyph('M', Face::REGULAR, false);
        assert!(font.emoji_cache.is_empty() && font.cache.len() == 1);
    }

    #[test]
    fn configured_emoji_families_come_first() {
        let configured = names(&["Hack", " OpenMoji Emoji "]);
        let order: Vec<&str> = emoji_order(&configured).collect();
        assert_eq!(order[..2], ["OpenMoji Emoji", EMOJI_FAMILIES[0]]);
        assert_eq!(order.len(), 1 + EMOJI_FAMILIES.len());
    }

    #[test]
    fn computes_positive_cell_size() {
        let Some(font) = system_font() else { return };
        let cell = font.cell_size();
        assert!(cell.width > 0 && cell.height > cell.width);
        assert!(font.baseline() > 0 && font.baseline() <= cell.height as i32);
    }

    #[test]
    fn rasterizes_and_caches_glyphs() {
        let Some(mut font) = system_font() else {
            return;
        };
        let glyph = font.glyph('A', Face::REGULAR, false);
        assert!(glyph.width > 0 && glyph.coverage.iter().any(|&a| a > 0));
        assert!(
            font.glyph(' ', Face::BOLD, false)
                .coverage
                .iter()
                .all(|&a| a == 0)
        );
        assert_eq!(font.cache.len(), 2);
    }

    #[test]
    fn family_order_puts_the_requested_family_first() {
        let order = family_order(Some("JetBrains Mono"));
        assert_eq!(order[0], Family::Name("JetBrains Mono"));
        assert_eq!(order[1], Family::Monospace);
        assert_eq!(order.len(), FALLBACK_FAMILIES.len() + 2);
    }

    #[test]
    fn family_order_without_request_starts_at_monospace() {
        let order = family_order(None);
        assert_eq!(order[0], Family::Monospace);
        assert_eq!(order[1], Family::Name(FALLBACK_FAMILIES[0]));
        assert_eq!(family_order(Some("  ")), order, "blank means unset");
    }

    #[test]
    fn first_available_family_wins_in_order() {
        let installed = ["Fira Code", "Hack"];
        let available = |name: &str| installed.contains(&name);
        let requested = names(&["JetBrainsMono Nerd Font", " Hack ", "Fira Code"]);
        assert_eq!(first_available(&requested, available), Some("Hack"));
        let requested = names(&["", "Fira Code", "Hack"]);
        assert_eq!(first_available(&requested, available), Some("Fira Code"));
        assert_eq!(first_available(&names(&["Nope", "  "]), available), None);
        assert_eq!(first_available(&[], available), None);
    }

    #[test]
    fn unknown_family_falls_back_to_a_monospace_font() {
        let missing = names(&["No Such Font Family 1234", "Nor This One 5678"]);
        let Ok(faces) = FontFaces::system(&missing, &[]) else {
            return;
        };
        assert!(!faces.is_family("No Such Font Family 1234"));
        assert_eq!(faces.requested_family(), None);
        assert!(!faces.family().is_empty());
        let fallback = FontFaces::system(&[], &[]).unwrap();
        assert_eq!(faces.family(), fallback.family());
    }

    #[test]
    fn first_installed_family_of_a_list_is_used() {
        let Ok(system) = FontFaces::system(&[], &[]) else {
            return;
        };
        let installed = system.family().to_owned();
        let requested = names(&["No Such Font Family 1234", &installed]);
        let faces = FontFaces::system(&requested, &[]).unwrap();
        assert_eq!(faces.requested_family(), Some(installed.as_str()));
        assert!(faces.is_family(&installed));
    }

    #[test]
    fn faces_build_fonts_at_any_size() {
        let Ok(faces) = FontFaces::system(&[], &[]) else {
            return;
        };
        let small = faces.font(10.0).unwrap().cell_size();
        let large = faces.font(30.0).unwrap().cell_size();
        assert!(large.height > small.height && large.width > small.width);
        assert!(faces.is_family(&faces.family().to_uppercase()));
    }

    #[test]
    fn rejects_invalid_font_data() {
        assert!(Font::from_bytes(vec![0; 16], 0, None, DEFAULT_PX).is_err());
    }

    /// A Nerd Font folder icon, absent from the primary test font.
    const ICON: char = '\u{e5ff}';
    /// Pixel size of the test fonts: 1 px per 50 font units.
    const PX: f32 = 20.0;

    /// A font of box glyphs for `primary` (600 units wide, so 12 px
    /// cells) with one fallback face per `(chars, advance)`.
    fn box_fonts(primary: &[char], fallbacks: &[(&[char], u16)]) -> Font {
        let font = Font::from_bytes(test_font::box_font(primary, 600), 0, None, PX).unwrap();
        let faces = fallbacks
            .iter()
            .map(|&(chars, advance)| {
                FallbackFace::from_bytes(test_font::box_font(chars, advance), 0)
            })
            .collect();
        font.with_fallbacks(faces)
    }

    fn inked(glyph: &Glyph) -> bool {
        glyph.coverage.iter().any(|&a| a > 0)
    }

    #[test]
    fn missing_glyph_without_fallback_is_blank() {
        let mut font = box_fonts(&['M'], &[]);
        assert!(inked(font.glyph('M', Face::REGULAR, false)));
        assert!(!inked(font.glyph(ICON, Face::REGULAR, false)));
    }

    #[test]
    fn missing_glyph_comes_from_the_first_fallback_that_has_it() {
        let mut font = box_fonts(
            &['M'],
            &[(&['x'], 600), (&[ICON], 400), (&[ICON, 'y'], 600)],
        );
        let primary_cell = box_fonts(&['M'], &[]).cell_size();
        assert_eq!(font.cell_size(), primary_cell, "fallbacks keep the cell");
        // 400-unit face: 200 units (4 px) of ink, centered in the 12 px cell.
        let icon = font.glyph(ICON, Face::REGULAR, false).clone();
        assert!(inked(&icon));
        assert_eq!((icon.xmin, icon.width), (4, 4));
        let y = font.glyph('y', Face::REGULAR, false);
        assert_eq!((y.xmin, y.width), (2, 8), "only the last face has it");
    }

    const ACUTE: char = '\u{301}';

    /// A face with `chars` drawn like a combining mark: zero advance and
    /// 200 units (4 px) of ink 300..100 units left of the pen.
    fn mark_face(chars: &[char]) -> FallbackFace {
        FallbackFace::from_bytes(test_font::ink_font(chars, 0, -300, -100), 0)
    }

    #[test]
    fn combining_marks_are_centered_in_the_cells_of_their_base() {
        let fallback = box_fonts(&['M'], &[]).with_fallbacks(vec![mark_face(&[ACUTE])].into());
        let primary = Font::from_bytes(
            test_font::ink_font(&['M', ACUTE], 600, -300, -100),
            0,
            None,
            PX,
        )
        .unwrap();
        for mut font in [fallback, primary] {
            let narrow = font.glyph(ACUTE, Face::REGULAR, false).clone();
            assert!(inked(&narrow));
            // (12 - 4) / 2 in one cell, (24 - 4) / 2 across two.
            assert_eq!((narrow.xmin, narrow.width), (4, 4));
            let wide = font.glyph(ACUTE, Face::REGULAR, true);
            assert_eq!((wide.xmin, wide.width), (10, 4));
        }
    }

    #[test]
    fn invisible_zero_width_chars_draw_nothing_even_when_a_face_maps_them() {
        let invisible = ['\u{200d}', '\u{fe0f}', '\u{e0101}'];
        let mut font = Font::from_bytes(test_font::box_font(&invisible, 600), 0, None, PX).unwrap();
        for ch in invisible {
            assert!(!inked(font.glyph(ch, Face::REGULAR, false)), "{ch:?}");
        }
    }

    #[test]
    fn primary_glyphs_win_over_fallbacks() {
        let mut font = box_fonts(&['M'], &[(&['M'], 400)]);
        let m = font.glyph('M', Face::REGULAR, false);
        assert_eq!((m.xmin, m.width), (2, 8));
    }

    #[test]
    fn wide_fallback_glyphs_are_scaled_into_the_cell() {
        let mut font = box_fonts(&['M'], &[(&[ICON], 1500)]);
        let cell = font.cell_size();
        let icon = font.glyph(ICON, Face::REGULAR, false).clone();
        assert!(inked(&icon));
        assert!(icon.xmin >= 0, "starts inside the cell: {}", icon.xmin);
        assert!(icon.xmin + icon.width as i32 <= cell.width as i32);
        assert!(icon.height < 14, "scaled down with the width");
    }

    #[test]
    fn wide_glyphs_are_fitted_into_two_cells() {
        let mut font = box_fonts(&['M'], &[(&[ICON], 1500)]);
        let cell = font.cell_size().width as i32;
        let narrow = font.glyph(ICON, Face::REGULAR, false).clone();
        let wide = font.glyph(ICON, Face::REGULAR, true).clone();
        assert!(
            wide.width > narrow.width,
            "cached apart from the narrow one"
        );
        assert!(
            wide.width as i32 > cell,
            "wider than one cell: {}",
            wide.width
        );
        assert!(wide.xmin >= 0 && wide.xmin + wide.width as i32 <= 2 * cell);
    }

    #[test]
    fn bold_falls_back_to_the_regular_face_first() {
        let regular = test_font::box_font(&['M', 'A'], 600);
        let bold = test_font::box_font(&['M'], 600);
        let mut font = Font::from_bytes(regular, 0, Some((bold, 0)), PX).unwrap();
        assert!(inked(font.glyph('A', Face::BOLD, false)));
    }

    #[test]
    fn box_and_block_chars_are_built_in_and_fill_the_cell() {
        let mut font = box_fonts(&['M', '█', '─'], &[]);
        let cell = font.cell_size();
        let (width, height) = (cell.width as usize, cell.height as usize);
        // Placed at pen x + xmin and baseline - ymin - height: the cell origin.
        let top = font.baseline() - cell.height as i32;
        for face in [Face::REGULAR, Face::BOLD, Face::ITALIC] {
            let full = font.glyph('█', face, false);
            assert_eq!((full.xmin, full.ymin), (0, top), "{face:?}");
            assert_eq!((full.width, full.height), (width, height));
            assert!(full.coverage.iter().all(|&a| a == 255));
        }
        let wide = font.glyph('█', Face::REGULAR, true);
        assert_eq!((wide.width, wide.height), (2 * width, height));
        let line = font.glyph('─', Face::REGULAR, false);
        assert_eq!((line.xmin, line.width), (0, width), "edge to edge");
    }

    #[test]
    fn built_in_glyphs_can_be_turned_off() {
        let mut font = box_fonts(&['M', '█'], &[]).with_builtin_glyphs(false);
        let full = font.glyph('█', Face::REGULAR, false);
        assert_eq!((full.xmin, full.width), (2, 8), "the font's own box");
        let mut font = font.with_builtin_glyphs(true);
        assert_eq!(font.glyph('█', Face::REGULAR, false).xmin, 0);
    }

    /// Faces of box glyphs: `primary` with a bold face, plus one
    /// fallback per `fallbacks` entry.
    fn box_faces(primary: &[char], fallbacks: &[&[char]]) -> FontFaces {
        let faces = fallbacks
            .iter()
            .map(|&chars| FallbackFace::from_bytes(test_font::box_font(chars, 600), 0))
            .collect();
        FontFaces::from_bytes(
            test_font::box_font(primary, 600),
            Some(test_font::box_font(primary, 600)),
            faces,
        )
    }

    #[test]
    fn fonts_of_one_size_share_the_faces_parsed_once() {
        let faces = box_faces(&['M'], &[]);
        let (a, b) = (faces.font(PX).unwrap(), faces.font(PX).unwrap());
        assert!(a.shares_faces(&b), "parsed once for both");
        let larger = faces.font(PX * 2.0).unwrap();
        assert!(!a.shares_faces(&larger), "another size parses its own");
        assert!(larger.cell_size().width > a.cell_size().width);
        drop((a, b));
        let again = faces.font(PX).unwrap();
        assert!(again.shares_faces(&faces.font(PX).unwrap()));
    }

    #[test]
    fn a_cloned_font_shares_its_faces_and_not_its_cache() {
        let mut font = box_fonts(&['M'], &[]);
        font.glyph('M', Face::REGULAR, false);
        let copy = font.clone();
        assert!(copy.shares_faces(&font));
        assert!(copy.cache.is_empty(), "the clone rasterizes on its own");
    }

    #[test]
    fn fallback_faces_are_parsed_on_the_first_glyph_they_draw() {
        let faces = box_faces(&['M'], &[&['x'], &[ICON]]);
        let mut font = faces.font(PX).unwrap();
        let parsed = |faces: &FontFaces| -> Vec<bool> {
            faces
                .fallbacks
                .iter()
                .map(FallbackFace::is_parsed)
                .collect()
        };
        assert_eq!(parsed(&faces), [false, false], "none parsed up front");
        font.glyph('M', Face::REGULAR, false);
        assert_eq!(parsed(&faces), [false, false], "the primary has M");
        assert!(inked(font.glyph('x', Face::REGULAR, false)));
        assert_eq!(parsed(&faces), [true, false]);
        assert!(inked(font.glyph(ICON, Face::REGULAR, false)));
        assert_eq!(parsed(&faces), [true, true]);
        let other = faces.font(PX * 2.0).unwrap();
        assert!(Arc::ptr_eq(&other.fallbacks, &font.fallbacks), "shared");
    }

    #[test]
    fn a_fallback_face_that_fails_to_parse_is_skipped_and_remembered() {
        let broken = FallbackFace::from_bytes(vec![0; 16], 0);
        let good = FallbackFace::from_bytes(test_font::box_font(&[ICON], 600), 0);
        let mut font = box_fonts(&['M'], &[]).with_fallbacks(vec![broken, good].into());
        assert!(
            inked(font.glyph(ICON, Face::REGULAR, false)),
            "the next face draws it"
        );
        assert!(font.fallbacks[0].failed());
        assert!(!font.fallbacks[0].is_parsed());
    }

    #[test]
    fn a_char_no_fallback_has_parses_none_of_them() {
        let faces = box_faces(&['M'], &[&['x'], &['y'], &[ICON]]);
        let mut font = faces.font(PX).unwrap();
        assert!(!inked(font.glyph('\u{2603}', Face::REGULAR, false)));
        assert!(!inked(font.glyph(ACUTE, Face::REGULAR, false)), "marks too");
        assert!(
            faces.fallbacks.iter().all(|face| !face.is_parsed()),
            "{:?}",
            faces.fallbacks
        );
        assert!(inked(font.glyph(ICON, Face::REGULAR, false)));
        let parsed: Vec<bool> = faces
            .fallbacks
            .iter()
            .map(FallbackFace::is_parsed)
            .collect();
        assert_eq!(parsed, [false, false, true], "only the face that has it");
    }

    #[test]
    fn a_fallback_file_that_cannot_be_read_is_remembered_as_failed() {
        let missing = FallbackFace::new(
            FaceSource::File(PathBuf::from("/nonexistent/nxgterm-test.ttf")),
            0,
        );
        let good = FallbackFace::from_bytes(test_font::box_font(&[ICON], 600), 0);
        let mut font = box_fonts(&['M'], &[]).with_fallbacks(vec![missing, good].into());
        assert!(inked(font.glyph(ICON, Face::REGULAR, false)));
        assert!(font.fallbacks[0].failed());
        assert!(!font.fallbacks[0].is_parsed());
    }

    #[test]
    fn a_fallback_index_past_the_collection_is_remembered_as_failed() {
        let face = FallbackFace::from_bytes(test_font::box_font(&[ICON], 600), 3);
        let mut font = box_fonts(&['M'], &[]).with_fallbacks(vec![face].into());
        assert!(!inked(font.glyph(ICON, Face::REGULAR, false)));
        assert!(font.fallbacks[0].failed());
    }

    /// A font whose table directory has one `cmap` record at `offset`,
    /// `len` bytes long, followed by `body`.
    fn forged_cmap(offset: u32, len: u32, body: &[u8]) -> Vec<u8> {
        let mut data = vec![0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
        data.extend_from_slice(b"cmap");
        data.extend_from_slice(&[0; 4]); // Checksum.
        data.extend_from_slice(&offset.to_be_bytes());
        data.extend_from_slice(&len.to_be_bytes());
        data.extend_from_slice(body);
        data
    }

    #[test]
    fn a_cmap_past_the_end_of_the_file_is_never_read() {
        for (offset, len) in [(28, 0x7fff_ffff), (28, 9), (0xffff_fff0, 4), (28, 64 << 20)] {
            let data = forged_cmap(offset, len, &[0; 8]);
            let mut largest = 0;
            let cmap = cmap_table(0, data.len() as u64, |at, len| {
                largest = largest.max(len);
                let start = usize::try_from(at).ok()?;
                data.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
            });
            assert!(cmap.is_none(), "{offset} {len}");
            assert!(largest <= 16, "asked for {largest} bytes at {offset}");
        }
        // Past the sane maximum, even in a file that large.
        let data = forged_cmap(28, 64 << 20, &[]);
        let mut largest = 0;
        let cmap = cmap_table(0, u64::MAX, |at, len| {
            largest = largest.max(len);
            let start = usize::try_from(at).ok()?;
            data.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
        });
        assert!(cmap.is_none());
        assert!(largest <= 16, "asked for {largest} bytes");
        let data = forged_cmap(28, 8, &[7; 8]);
        let cmap = cmap_table(0, data.len() as u64, |at, len| {
            let start = usize::try_from(at).ok()?;
            data.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
        });
        assert_eq!(cmap.unwrap(), [7; 8], "a cmap inside the file is read");
    }

    #[test]
    fn coverage_matches_the_chars_fontdue_maps() {
        let mut faces = vec![FallbackFace::from_bytes(
            test_font::box_font(&['a', 'b', 'c', 'x', ICON], 600),
            0,
        )];
        // The first installed fallback, when there is one (a real cmap).
        if let Ok(system) = FontFaces::system(&[], &[])
            && let Some(face) = system.fallbacks.first()
        {
            faces.push(FallbackFace::new(face.source.clone(), face.index));
        }
        for face in &faces {
            let coverage = Coverage::read(&face.source, face.index).unwrap();
            let parsed = face.get().unwrap();
            let mut mapped: Vec<u32> = parsed.chars().keys().map(|&ch| ch.into()).collect();
            mapped.sort_unstable();
            let covered: Vec<u32> = coverage.0.iter().flat_map(|&(a, b)| a..=b).collect();
            assert_eq!(covered, mapped);
            assert!(!coverage.contains('\u{10fffd}'));
        }
    }

    #[test]
    fn system_fallback_families_name_each_fallback_face_in_order() {
        let Ok(faces) = FontFaces::system(&[], &[]) else {
            return;
        };
        let families = faces.fallback_families();
        assert_eq!(families.len(), faces.fallbacks.len());
        let mut unique = families.to_vec();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), families.len(), "each family once");
        assert!(faces.fallbacks.iter().all(|face| !face.is_parsed()));
    }

    #[test]
    fn the_glyph_cache_is_cleared_past_its_byte_budget() {
        let chars: Vec<char> = ('a'..='z').collect();
        let mut font = box_fonts(&chars, &[]);
        let one = font.glyph('a', Face::REGULAR, false).coverage.len();
        font.cache_budget = one * 4;
        for &ch in &chars {
            let glyph = font.glyph(ch, Face::REGULAR, false);
            assert!(inked(glyph), "{ch}");
            assert!(font.cache_bytes <= font.cache_budget, "{ch}");
        }
        assert!(font.cache.len() <= 4);
        assert!(
            font.cache.contains_key(&('z', Face::REGULAR, false)),
            "the last stays"
        );
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn fallback_families_put_configured_ones_first_and_skip_missing_ones() {
        let installed = names(&["DejaVu Sans", "My Icons", "Noto Sans Symbols 2"]);
        let order = fallback_order(&names(&["my icons", "Not Installed"]), &installed);
        assert_eq!(order, ["My Icons", "Noto Sans Symbols 2", "DejaVu Sans"]);
    }

    #[test]
    fn fallback_families_follow_the_documented_default_order() {
        let installed = names(&[
            "Apple Symbols",
            "DejaVu Sans",
            "Noto Sans Symbols",
            "Noto Sans Symbols 2",
            "Segoe UI Emoji",
            "Segoe UI Symbol",
            "Symbols Nerd Font",
            "Symbols Nerd Font Mono",
        ]);
        let order = fallback_order(&[], &installed);
        assert_eq!(
            order,
            [
                "Symbols Nerd Font Mono",
                "Symbols Nerd Font",
                "Noto Sans Symbols 2",
                "Noto Sans Symbols",
                "DejaVu Sans",
                "Segoe UI Symbol",
                "Apple Symbols",
                "Segoe UI Emoji",
            ]
        );
    }

    #[test]
    fn fallback_families_pick_one_nerd_font_preferring_mono() {
        let installed = names(&[
            "MesloLGS Nerd Font Propo",
            "FiraCode Nerd Font",
            "FiraCode Nerd Font Mono",
            "Arimo Nerd Font Mono",
            "DejaVu Sans",
        ]);
        let order = fallback_order(&names(&["DejaVu Sans"]), &installed);
        assert_eq!(order, ["DejaVu Sans", "Arimo Nerd Font Mono"]);
        let installed = names(&["Hack Nerd Font Propo", "Hack Nerd Font"]);
        assert_eq!(fallback_order(&[], &installed), ["Hack Nerd Font"]);
    }
}
