use crate::term::BufWrite as _;

/// Represents a foreground or background color for cells.
#[derive(Eq, PartialEq, Debug, Copy, Clone, Default)]
pub enum Color {
    /// The default terminal color.
    #[default]
    Default,

    /// An indexed terminal color.
    Idx(u8),

    /// An RGB terminal color. The parameters are (red, green, blue).
    Rgb(u8, u8, u8),
}

const TEXT_MODE_BOLD: u8 = 0b0000_0001;
const TEXT_MODE_DIM: u8 = 0b0000_0010;
const TEXT_MODE_ITALIC: u8 = 0b0000_0100;
const TEXT_MODE_INVERSE: u8 = 0b0000_1000;
const TEXT_MODE_BLINK: u8 = 0b0001_0000;
const TEXT_MODE_INVISIBLE: u8 = 0b0010_0000;
const TEXT_MODE_STRIKETHROUGH: u8 = 0b0100_0000;

/// The underline presentation requested for a cell.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnderlineStyle {
    /// No underline.
    #[default]
    None,
    /// A single solid underline.
    Single,
    /// A double solid underline.
    Double,
    /// A curly underline.
    Curly,
    /// A dotted underline.
    Dotted,
    /// A dashed underline.
    Dashed,
}

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Attrs {
    pub fgcolor: Color,
    pub bgcolor: Color,
    pub underline_color: Color,
    pub underline_style: UnderlineStyle,
    pub hyperlink_id: Option<u32>,
    pub mode: u8,
}

impl Attrs {
    pub fn bold(&self) -> bool {
        self.mode & TEXT_MODE_BOLD != 0
    }

    pub fn dim(&self) -> bool {
        self.mode & TEXT_MODE_DIM != 0
    }

    pub fn set_bold(&mut self) {
        self.mode |= TEXT_MODE_BOLD;
    }

    pub fn set_dim(&mut self) {
        self.mode |= TEXT_MODE_DIM;
    }

    pub fn set_normal_intensity(&mut self) {
        self.mode &= !(TEXT_MODE_BOLD | TEXT_MODE_DIM);
    }

    pub fn italic(&self) -> bool {
        self.mode & TEXT_MODE_ITALIC != 0
    }

    pub fn set_italic(&mut self, italic: bool) {
        if italic {
            self.mode |= TEXT_MODE_ITALIC;
        } else {
            self.mode &= !TEXT_MODE_ITALIC;
        }
    }

    pub fn underline(&self) -> bool {
        self.underline_style != UnderlineStyle::None
    }

    pub fn set_underline(&mut self, underline: bool) {
        self.underline_style = if underline {
            UnderlineStyle::Single
        } else {
            UnderlineStyle::None
        };
    }

    pub fn set_underline_style(&mut self, style: UnderlineStyle) {
        self.underline_style = style;
    }

    pub fn blink(&self) -> bool {
        self.mode & TEXT_MODE_BLINK != 0
    }

    pub fn set_blink(&mut self, blink: bool) {
        self.set_mode(TEXT_MODE_BLINK, blink);
    }

    pub fn invisible(&self) -> bool {
        self.mode & TEXT_MODE_INVISIBLE != 0
    }

    pub fn set_invisible(&mut self, invisible: bool) {
        self.set_mode(TEXT_MODE_INVISIBLE, invisible);
    }

    pub fn strikethrough(&self) -> bool {
        self.mode & TEXT_MODE_STRIKETHROUGH != 0
    }

    pub fn set_strikethrough(&mut self, strikethrough: bool) {
        self.set_mode(TEXT_MODE_STRIKETHROUGH, strikethrough);
    }

    fn set_mode(&mut self, mode: u8, enabled: bool) {
        if enabled {
            self.mode |= mode;
        } else {
            self.mode &= !mode;
        }
    }

    pub fn inverse(&self) -> bool {
        self.mode & TEXT_MODE_INVERSE != 0
    }

    pub fn set_inverse(&mut self, inverse: bool) {
        if inverse {
            self.mode |= TEXT_MODE_INVERSE;
        } else {
            self.mode &= !TEXT_MODE_INVERSE;
        }
    }

    pub fn write_escape_code_diff(&self, contents: &mut Vec<u8>, other: &Self) {
        if self != other && self == &Self::default() {
            crate::term::ClearAttrs.write_buf(contents);
            return;
        }

        let attrs = crate::term::Attrs::default();

        let attrs = if self.fgcolor == other.fgcolor {
            attrs
        } else {
            attrs.fgcolor(self.fgcolor)
        };
        let attrs = if self.bgcolor == other.bgcolor {
            attrs
        } else {
            attrs.bgcolor(self.bgcolor)
        };
        let attrs = if self.bold() == other.bold() && self.dim() == other.dim() {
            attrs
        } else {
            attrs.intensity(if self.bold() {
                crate::term::Intensity::Bold
            } else if self.dim() {
                crate::term::Intensity::Dim
            } else {
                crate::term::Intensity::Normal
            })
        };
        let attrs = if self.italic() == other.italic() {
            attrs
        } else {
            attrs.italic(self.italic())
        };
        let attrs = if self.underline() == other.underline() {
            attrs
        } else {
            attrs.underline(self.underline())
        };
        let attrs = if self.inverse() == other.inverse() {
            attrs
        } else {
            attrs.inverse(self.inverse())
        };

        attrs.write_buf(contents);
    }
}
