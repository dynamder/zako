//! Faces are resolved to concrete colours on the owner side. The UI thread
//! only sees ids; it never needs editor state.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Reset,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Gray,
    DarkGray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightMagenta,
    LightCyan,
    White,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Face {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
}

impl Face {
    pub fn fg(color: Color) -> Self {
        Self {
            fg: Some(color),
            ..Self::default()
        }
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn bg(mut self, color: Color) -> Self {
        self.bg = Some(color);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceId {
    Default,
    ModeLine,
    ModeLineInactive,
    Minibuffer,
    MinibufferPrompt,
    Echo,
    EchoError,
}

#[derive(Clone, Debug)]
pub struct FaceTable {
    default: Face,
    mode_line: Face,
    mode_line_inactive: Face,
    minibuffer: Face,
    minibuffer_prompt: Face,
    echo: Face,
    echo_error: Face,
}

impl Default for FaceTable {
    fn default() -> Self {
        Self {
            default: Face::default(),
            mode_line: Face {
                fg: Some(Color::Black),
                bg: Some(Color::Cyan),
                bold: true,
                ..Face::default()
            },
            mode_line_inactive: Face {
                fg: Some(Color::Gray),
                bg: Some(Color::DarkGray),
                ..Face::default()
            },
            minibuffer: Face::default(),
            minibuffer_prompt: Face::fg(Color::Cyan).bold(),
            echo: Face::fg(Color::Gray),
            echo_error: Face::fg(Color::LightRed),
        }
    }
}

impl FaceTable {
    pub fn get(&self, id: FaceId) -> Face {
        match id {
            FaceId::Default => self.default,
            FaceId::ModeLine => self.mode_line,
            FaceId::ModeLineInactive => self.mode_line_inactive,
            FaceId::Minibuffer => self.minibuffer,
            FaceId::MinibufferPrompt => self.minibuffer_prompt,
            FaceId::Echo => self.echo,
            FaceId::EchoError => self.echo_error,
        }
    }

    pub fn set(&mut self, id: FaceId, face: Face) {
        match id {
            FaceId::Default => self.default = face,
            FaceId::ModeLine => self.mode_line = face,
            FaceId::ModeLineInactive => self.mode_line_inactive = face,
            FaceId::Minibuffer => self.minibuffer = face,
            FaceId::MinibufferPrompt => self.minibuffer_prompt = face,
            FaceId::Echo => self.echo = face,
            FaceId::EchoError => self.echo_error = face,
        }
    }
}
