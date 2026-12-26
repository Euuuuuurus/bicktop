use std::cell::RefCell;
use std::collections::HashMap;

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteFontCollection, IDWriteInlineObject, IDWriteTextFormat, IDWriteTextLayout,
};
use windows::core::{BOOL, PCWSTR, w};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FontFamily {
    Ui,
    Mono,
    Icon,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum VAlign {
    Center,
}

#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub family: FontFamily,
    pub size: f32,
    pub weight: u16,
    pub italic: bool,
    pub color: D2D1_COLOR_F,
    pub align: HAlign,
    pub valign: VAlign,
    pub single_line: bool,
    pub ellipsis: bool,
}

impl TextStyle {
    #[must_use]
    pub const fn ui(size: f32, weight: u16, color: D2D1_COLOR_F) -> Self {
        Self {
            family: FontFamily::Ui,
            size,
            weight,
            italic: false,
            color,
            align: HAlign::Left,
            valign: VAlign::Center,
            single_line: true,
            ellipsis: true,
        }
    }

    #[must_use]
    pub const fn mono(size: f32, weight: u16, color: D2D1_COLOR_F) -> Self {
        Self {
            family: FontFamily::Mono,
            size,
            weight,
            italic: false,
            color,
            align: HAlign::Left,
            valign: VAlign::Center,
            single_line: true,
            ellipsis: true,
        }
    }

    #[must_use]
    pub const fn icon(size: f32, weight: u16, color: D2D1_COLOR_F) -> Self {
        Self {
            family: FontFamily::Icon,
            size,
            weight,
            italic: false,
            color,
            align: HAlign::Center,
            valign: VAlign::Center,
            single_line: true,
            ellipsis: false,
        }
    }

    #[must_use]
    pub const fn align(mut self, align: HAlign) -> Self {
        self.align = align;
        self
    }

    #[must_use]
    pub const fn valign(mut self, valign: VAlign) -> Self {
        self.valign = valign;
        self
    }

    #[must_use]
    pub const fn wrap(mut self) -> Self {
        self.single_line = false;
        self.ellipsis = false;
        self
    }

    #[must_use]
    pub const fn italic(mut self) -> Self {
        self.italic = true;
        self
    }
}

const MAX_TEXT_LAYOUT_CACHE_ENTRIES: usize = 4_096;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct TextFormatKey {
    family: FontFamily,
    size_bits: u32,
    weight: u16,
    italic: bool,
    align: HAlign,
    valign: VAlign,
    single_line: bool,
    ellipsis: bool,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct TextLayoutKey {
    format: TextFormatKey,
    value: String,
    width_bits: u32,
    height_bits: u32,
}

/// Resolves installed fonts once and reuses DirectWrite formats and layouts.
pub struct TextRenderer {
    factory: IDWriteFactory,
    fonts: Option<IDWriteFontCollection>,
    ui_family: Vec<u16>,
    mono_family: Vec<u16>,
    icon_family: Option<Vec<u16>>,
    formats: RefCell<HashMap<TextFormatKey, IDWriteTextFormat>>,
    layouts: RefCell<HashMap<TextLayoutKey, IDWriteTextLayout>>,
}

impl TextRenderer {
    pub fn new() -> Result<Self, String> {
        // SAFETY: COM is initialized by the caller. A shared DirectWrite
        // factory is thread-safe and is only used from Bicktop's main thread.
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
            .map_err(|error| format!("创建 DirectWrite 工厂失败：{error}"))?;

        let mut fonts = None;
        // SAFETY: The out pointer is valid and the factory is live.
        unsafe { factory.GetSystemFontCollection(&mut fonts, false) }
            .map_err(|error| format!("枚举系统字体失败：{error}"))?;

        let ui_family = resolve_family(
            &factory,
            fonts.as_ref(),
            &["Segoe UI Variable", "Segoe UI", "Microsoft YaHei UI"],
        );
        let mono_family = resolve_family(
            &factory,
            fonts.as_ref(),
            &["Cascadia Mono", "Cascadia Code", "Consolas"],
        );
        let icon_family = resolve_optional_family(
            &factory,
            fonts.as_ref(),
            &["Segoe Fluent Icons", "Segoe MDL2 Assets"],
        );

        Ok(Self {
            factory,
            fonts,
            ui_family,
            mono_family,
            icon_family,
            formats: RefCell::new(HashMap::new()),
            layouts: RefCell::new(HashMap::new()),
        })
    }

    #[must_use]
    pub fn icon_font_available(&self) -> bool {
        self.icon_family.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        target: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        value: &str,
        style: &TextStyle,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Result<(), String> {
        if width <= 0.0 || height <= 0.0 {
            return Ok(());
        }
        let format_key = TextFormatKey {
            family: style.family,
            size_bits: style.size.max(1.0).to_bits(),
            weight: style.weight.clamp(100, 900),
            italic: style.italic,
            align: style.align,
            valign: style.valign,
            single_line: style.single_line,
            ellipsis: style.ellipsis,
        };
        let format = self.format(format_key)?;
        let layout_key = TextLayoutKey {
            format: format_key,
            value: value.to_owned(),
            width_bits: width.to_bits(),
            height_bits: height.to_bits(),
        };
        let layout = if let Some(layout) = self.layouts.borrow().get(&layout_key).cloned() {
            layout
        } else {
            let encoded: Vec<u16> = value.encode_utf16().collect();
            // SAFETY: `encoded` is a live UTF-16 slice and the format is live.
            let layout = unsafe {
                self.factory
                    .CreateTextLayout(&encoded, &format, width, height)
            }
            .map_err(|error| format!("创建文本布局失败：{error}"))?;
            let mut layouts = self.layouts.borrow_mut();
            if layouts.len() >= MAX_TEXT_LAYOUT_CACHE_ENTRIES {
                layouts.clear();
            }
            layouts.insert(layout_key, layout.clone());
            layout
        };
        // SAFETY: The layout and brush are compatible objects rendered on the
        // same Direct2D render target. `style.color` is copied before SetColor
        // so callers can reuse one solid-color brush for every label.
        let color = style.color;
        // SAFETY: The layout and brush belong to this Direct2D target, and the color is copied first.
        unsafe {
            brush.SetColor(&color);
            target.DrawTextLayout(
                Vector2 { x, y },
                &layout,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    fn format(&self, key: TextFormatKey) -> Result<IDWriteTextFormat, String> {
        if let Some(format) = self.formats.borrow().get(&key).cloned() {
            return Ok(format);
        }
        let family = match key.family {
            FontFamily::Ui => &self.ui_family,
            FontFamily::Mono => &self.mono_family,
            FontFamily::Icon => self
                .icon_family
                .as_ref()
                .ok_or_else(|| "系统未安装 Segoe Fluent Icons 或 Segoe MDL2 Assets".to_owned())?,
        };
        let weight = DWRITE_FONT_WEIGHT(i32::from(key.weight));
        let style = if key.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let format = self
            .create_format(family, weight, style, f32::from_bits(key.size_bits))
            .map_err(|error| format!("创建文本格式失败：{error}"))?;

        // SAFETY: The format is live and all alignment values are valid
        // DirectWrite constants.
        unsafe {
            format
                .SetTextAlignment(match key.align {
                    HAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                    HAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    HAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                })
                .map_err(|error| format!("设置文本水平对齐失败：{error}"))?;
            format
                .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
                .map_err(|error| format!("设置文本垂直对齐失败：{error}"))?;
            format
                .SetWordWrapping(if key.single_line {
                    DWRITE_WORD_WRAPPING_NO_WRAP
                } else {
                    DWRITE_WORD_WRAPPING_WRAP
                })
                .map_err(|error| format!("设置文本换行失败：{error}"))?;
        }

        if key.ellipsis {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            // SAFETY: The text format and format's factory are live.
            let sign: IDWriteInlineObject = unsafe {
                self.factory
                    .CreateEllipsisTrimmingSign(&format)
                    .map_err(|error| format!("创建省略号失败：{error}"))?
            };
            // SAFETY: `trimming` and `sign` remain live through the call.
            unsafe { format.SetTrimming(&trimming, &sign) }
                .map_err(|error| format!("设置省略号失败：{error}"))?;
        }

        self.formats.borrow_mut().insert(key, format.clone());
        Ok(format)
    }

    fn create_format(
        &self,
        family: &[u16],
        weight: DWRITE_FONT_WEIGHT,
        style: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_STYLE,
        size: f32,
    ) -> windows::core::Result<IDWriteTextFormat> {
        // SAFETY: `family` is NUL-terminated UTF-16, the optional collection is
        // live, and all enum values are valid DirectWrite constants.
        unsafe {
            self.factory.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                self.fonts.as_ref(),
                weight,
                style,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-cn"),
            )
        }
    }
}

fn resolve_family(
    factory: &IDWriteFactory,
    collection: Option<&IDWriteFontCollection>,
    preferences: &[&str],
) -> Vec<u16> {
    resolve_optional_family(factory, collection, preferences)
        .unwrap_or_else(|| null_terminated(preferences.first().copied().unwrap_or("Segoe UI")))
}

fn resolve_optional_family(
    factory: &IDWriteFactory,
    collection: Option<&IDWriteFontCollection>,
    preferences: &[&str],
) -> Option<Vec<u16>> {
    preferences.iter().find_map(|preferred| {
        let encoded = null_terminated(preferred);
        family_exists(collection, factory, &encoded).then_some(encoded)
    })
}

fn family_exists(
    collection: Option<&IDWriteFontCollection>,
    factory: &IDWriteFactory,
    encoded: &[u16],
) -> bool {
    if let Some(collection) = collection {
        let mut index = 0_u32;
        let mut exists = BOOL(0);
        // SAFETY: `encoded` is NUL-terminated and out pointers are valid.
        unsafe { collection.FindFamilyName(PCWSTR(encoded.as_ptr()), &mut index, &mut exists) }
            .is_ok()
            && exists.as_bool()
    } else {
        font_is_available(factory, encoded)
    }
}

fn font_is_available(factory: &IDWriteFactory, encoded: &[u16]) -> bool {
    // SAFETY: The factory and NUL-terminated family string are live.
    unsafe {
        factory
            .CreateTextFormat(
                PCWSTR(encoded.as_ptr()),
                None::<&IDWriteFontCollection>,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.0,
                w!("zh-cn"),
            )
            .is_ok()
    }
}

fn null_terminated(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

pub const WEIGHT_NORMAL: u16 = 400;
pub const WEIGHT_SEMI_BOLD: u16 = 600;
pub const WEIGHT_BOLD: u16 = 700;

const _: () = {
    let _ = DWRITE_FONT_WEIGHT_NORMAL.0;
    let _ = DWRITE_FONT_WEIGHT_MEDIUM.0;
    let _ = DWRITE_FONT_WEIGHT_SEMI_BOLD.0;
    let _ = DWRITE_FONT_WEIGHT_BOLD.0;
};
