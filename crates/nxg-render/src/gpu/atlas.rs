//! Glyph atlas: an R8 coverage texture filled on demand from [`Font`]
//! glyphs and [`Mask`]s, and an RGBA one for color emoji.

use std::collections::HashMap;

use super::instance::{AtlasFull, GlyphSlot};
use super::packer::ShelfPacker;
use crate::font::{Face, Font};
use crate::shape::Mask;

/// What an atlas slot holds.
#[derive(Debug, Clone, Copy)]
pub enum Source<'a> {
    /// The glyph for `(char, face, wide)` from the font.
    Glyph(char, Face, bool),
    /// The color glyph for `(char, wide)`; a `None` slot means there is
    /// none, or that it can never fit.
    Emoji(char, bool),
    /// A shape's coverage.
    Mask(&'a Mask),
}

/// Slots are keyed like the CPU glyph cache, `(char, face, wide)`, or by the
/// [`Mask::key`] of their contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Glyph(char, Face, bool),
    Emoji(char, bool),
    Mask(u64),
}

/// Atlas edge in texels; fits thousands of glyphs at usual sizes and is
/// within the 2048 minimum every adapter supports.
const SIZE: u32 = 1024;

/// A texture and what is free of it.
#[derive(Debug)]
struct Sheet {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    packer: ShelfPacker,
}

impl Sheet {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, size: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            packer: ShelfPacker::new(size, size),
        }
    }

    /// Puts a `width x height` bitmap in a free place.
    fn upload(
        &mut self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        bytes: &[u8],
    ) -> Result<[u32; 2], AtlasFull> {
        let uv = self.packer.alloc(width, height).ok_or(AtlasFull)?;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: uv[0],
                    y: uv[1],
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes.len() as u32 / height),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(uv)
    }
}

/// The textures plus the slot of every glyph and mask uploaded so far.
#[derive(Debug)]
pub struct Atlas {
    coverage: Sheet,
    /// A single texel until the first emoji: most sessions show none.
    color: Sheet,
    has_color: bool,
    slots: HashMap<Key, Option<GlyphSlot>>,
}

impl Atlas {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            coverage: Sheet::new(device, wgpu::TextureFormat::R8Unorm, SIZE),
            color: Sheet::new(device, wgpu::TextureFormat::Rgba8Unorm, 1),
            has_color: false,
            slots: HashMap::new(),
        }
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.coverage.view
    }

    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.color.view
    }

    /// Whether the color texture has its full size; when this changes, bind
    /// groups with [`Atlas::color_view`] are to be made again.
    pub fn has_color(&self) -> bool {
        self.has_color
    }

    /// The slot for `source`, rasterizing and uploading it on first use.
    /// `None` means it has no ink (or can never fit the atlas).
    pub fn slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        font: &mut Font,
        source: Source<'_>,
    ) -> Result<Option<GlyphSlot>, AtlasFull> {
        let key = match source {
            Source::Glyph(ch, face, wide) => Key::Glyph(ch, face, wide),
            Source::Emoji(ch, wide) => Key::Emoji(ch, wide),
            Source::Mask(mask) => Key::Mask(mask.key()),
        };
        if let Some(&slot) = self.slots.get(&key) {
            return Ok(slot);
        }
        let (xmin, ymin, width, height, bytes) = match source {
            Source::Glyph(ch, face, wide) => {
                let glyph = font.glyph(ch, face, wide);
                let (width, height) = (glyph.width as u32, glyph.height as u32);
                (glyph.xmin, glyph.ymin, width, height, &glyph.coverage[..])
            }
            Source::Emoji(ch, wide) => match font.emoji(ch, wide) {
                Some(glyph) => {
                    let (width, height) = (glyph.width as u32, glyph.height as u32);
                    (glyph.xmin, glyph.ymin, width, height, &glyph.rgba[..])
                }
                None => (0, 0, 0, 0, &[][..]),
            },
            Source::Mask(mask) => (0, 0, mask.width(), mask.height(), mask.coverage()),
        };
        let slot = if width == 0 || height == 0 || width > SIZE || height > SIZE {
            None
        } else {
            let sheet = if matches!(source, Source::Emoji(..)) {
                if !self.has_color {
                    self.color = Sheet::new(device, wgpu::TextureFormat::Rgba8Unorm, SIZE);
                    self.has_color = true;
                }
                &mut self.color
            } else {
                &mut self.coverage
            };
            let uv = sheet.upload(queue, width, height, bytes)?;
            Some(GlyphSlot {
                xmin,
                ymin,
                width,
                height,
                uv,
            })
        };
        self.slots.insert(key, slot);
        Ok(slot)
    }

    /// Drops every glyph and mask; they are re-uploaded on next use.
    pub fn clear(&mut self) {
        self.coverage.packer.clear();
        self.color.packer.clear();
        self.slots.clear();
    }
}
