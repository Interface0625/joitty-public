/// Actions produced by the VT parser for the terminal state machine.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Print a character at the current cursor position.
    Print(char),

    /// C0 control: move cursor to column 0.
    CarriageReturn,

    /// C0 control: line feed (move cursor down, possibly scroll).
    Linefeed,

    /// C0 control: backspace (move cursor left by 1).
    Backspace,

    /// C0 control: horizontal tab.
    HorizontalTab,

    /// C0 control: bell.
    Bell,

    /// C0 control: shift out (activate G1 charset).
    ShiftOut,

    /// C0 control: shift in (activate G0 charset).
    ShiftIn,

    // -- CSI sequences --
    /// Move cursor up by `n` rows.
    CursorUp(u16),

    /// Move cursor down by `n` rows.
    CursorDown(u16),

    /// Move cursor forward (right) by `n` columns.
    CursorForward(u16),

    /// Move cursor backward (left) by `n` columns.
    CursorBackward(u16),

    /// Move cursor to absolute position (row, col). Both 0-indexed.
    CursorPosition { row: u16, col: u16 },

    /// Move cursor to column `n` (0-indexed).
    CursorCharAbsolute(u16),

    /// Move cursor to row `n` (0-indexed, within scroll region if DECOM set).
    CursorLineAbsolute(u16),

    /// Save cursor position and attributes.
    SaveCursorPosition,

    /// Restore cursor position and attributes.
    RestoreCursorPosition,

    /// Erase in display.
    EraseInDisplay(ClearMode),

    /// Erase in line.
    EraseInLine(LineClearMode),

    /// Insert `n` blank characters at cursor.
    InsertBlank(u16),

    /// Delete `n` characters at cursor.
    DeleteChars(u16),

    /// Insert `n` blank lines at cursor.
    InsertBlankLines(u16),

    /// Delete `n` lines at cursor.
    DeleteLines(u16),

    /// Erase `n` characters (replace with space, don't move cursor).
    EraseChars(u16),

    /// Scroll up by `n` lines.
    ScrollUp(u16),

    /// Scroll down by `n` lines.
    ScrollDown(u16),

    /// Set scrolling region (top, bottom). Both 0-indexed.
    SetScrollingRegion { top: u16, bottom: u16 },

    /// Set character attribute (SGR).
    SetAttribute(Attribute),

    /// Set tab stop at current column.
    TabSet,

    /// Clear tab stop(s).
    TabClear(TabulationClearMode),

    /// Reverse index (move cursor up, scroll down if at top).
    ReverseIndex,

    /// Set a terminal mode (SM / DECSET).
    SetMode(u16),

    /// Reset a terminal mode (RM / DECRST).
    ResetMode(u16),

    /// Set a private (DEC) mode.
    SetPrivateMode(u16),

    /// Reset a private (DEC) mode.
    ResetPrivateMode(u16),

    /// Set terminal title (OSC 0 / 2).
    SetTitle(String),

    /// Set foreground color via OSC 10.
    SetForegroundColor(String),

    /// Set background color via OSC 11.
    SetBackgroundColor(String),

    /// Clipboard operation (OSC 52).
    Clipboard(String),

    /// Set hyperlink (OSC 8). None clears the current hyperlink.
    SetHyperlink(Option<String>),

    /// Set working directory (OSC 7).
    SetWorkingDirectory(String),

    /// Report cursor position (response to DSR 6).
    ReportCursorPosition,

    /// Send primary device attributes (DA1).
    DeviceAttributes,

    /// Designate charset to slot.
    DesignateCharset(CharsetIndex, char),

    /// Cursor next line (move down n, then to column 0).
    CursorNextLine(u16),

    /// Cursor previous line (move up n, then to column 0).
    CursorPreviousLine(u16),

    /// Repeat last printed character n times (REP).
    RepeatLastChar(u16),

    /// Cursor backward tab (CBT) - move back n tab stops.
    CursorBackwardTab(u16),

    /// Send primary device attributes response (DA2).
    SecondaryDeviceAttributes,

    /// Report terminal version (XTVERSION, CSI > q).
    ReportTerminalVersion,

    /// Request terminal mode value (DECRQM).
    RequestMode(u16),

    /// Request private terminal mode value (DECRQM ?).
    RequestPrivateMode(u16),

    /// Full reset (RIS).
    Reset,

    /// Line wrap: next character wraps to the next line.
    Newline,

    /// Index: move cursor down, scroll if at bottom of scroll region.
    Index,

    /// Shell integration: OSC 133 prompt/command markers.
    PromptMark(PromptMark),

    /// Kitty keyboard protocol: push flags onto the stack (CSI > flags u).
    PushKittyKeyboard(u16),

    /// Kitty keyboard protocol: pop n entries from the stack (CSI < n u).
    PopKittyKeyboard(u16),

    /// Kitty keyboard protocol: query current flags (CSI ? u).
    QueryKittyKeyboard,

    /// Kitty graphics protocol command (APC G...ST).
    KittyGraphics(KittyGraphicsCommand),

    /// DECSCUSR: Set cursor style (CSI Ps SP q).
    /// 0/1=blinking block, 2=steady block, 3=blinking underline, 4=steady underline,
    /// 5=blinking bar, 6=steady bar.
    SetCursorStyle(u16),

    /// DECKPAM: Application keypad mode (ESC =).
    ApplicationKeypadMode,

    /// DECKPNM: Normal keypad mode (ESC >).
    NormalKeypadMode,

    /// Set indexed color (OSC 4).
    SetColorIndex { index: u8, color: String },

    /// Set cursor color (OSC 12).
    SetCursorColor(String),

    /// Reset indexed color (OSC 104). None = reset all.
    ResetColorIndex(Option<u8>),

    /// Reset foreground color (OSC 110).
    ResetForegroundColor,

    /// Reset background color (OSC 111).
    ResetBackgroundColor,

    /// Reset cursor color (OSC 112).
    ResetCursorColor,

    /// DECRQSS query (DCS $ q <selector> ST).
    DecrqssQuery(String),
    /// XTGETTCAP query: hex-encoded capability name.
    XtgettcapQuery(String),
}

/// Kitty graphics protocol action type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KittyGraphicsAction {
    /// Transmit image data (t/T or default).
    Transmit,
    /// Transmit and display (T or default with placement keys).
    TransmitAndDisplay,
    /// Display a previously transmitted image (p).
    Display,
    /// Delete images (d).
    Delete,
    /// Query terminal support (q).
    Query,
    /// Transmit animation frame data (a=f).
    TransmitFrame,
    /// Control animation playback (a=a).
    AnimateControl,
    /// Compose frame regions (a=c).
    ComposeFrame,
}

/// Kitty graphics image transmission medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KittyGraphicsTransmission {
    /// Direct: payload is base64-encoded image data.
    Direct,
    /// File: payload is base64-encoded absolute file path.
    File,
    /// Temporary file: payload is base64-encoded path in /tmp.
    TempFile,
    /// Shared memory: payload is base64-encoded shared memory name.
    SharedMemory,
}

/// Kitty graphics image format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KittyGraphicsFormat {
    /// 32-bit RGBA (default).
    Rgba,
    /// RGB (24-bit).
    Rgb,
    /// PNG (compressed).
    Png,
}

/// Kitty graphics delete target.
///
/// Each variant carries a `free_data` flag:
/// - `false` (lowercase `d=a/i/c/…`): delete placements only, keep image data for reuse.
/// - `true`  (uppercase `d=A/I/C/…`): delete image data as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KittyGraphicsDelete {
    /// Delete all images visible on screen.
    All { free_data: bool },
    /// Delete image by ID.
    ById { id: u32, free_data: bool },
    /// Delete all images at a specific cell.
    AtCursor { free_data: bool },
    /// Delete all images on the current column.
    Column { free_data: bool },
    /// Delete all images on the current row.
    Row { free_data: bool },
    /// Delete all images with a z-index.
    ByZIndex { z: i32, free_data: bool },
}

/// A parsed Kitty graphics protocol command.
#[derive(Debug, Clone, PartialEq)]
pub struct KittyGraphicsCommand {
    /// The action to perform.
    pub action: KittyGraphicsAction,
    /// Image ID (i=).
    pub id: u32,
    /// Image number for display (I=).
    pub image_number: u32,
    /// Placement ID (p=).
    pub placement_id: u32,
    /// Transmission medium (t=).
    pub transmission: KittyGraphicsTransmission,
    /// Image format (f=).
    pub format: KittyGraphicsFormat,
    /// Source image width in pixels (s=).
    pub src_width: u32,
    /// Source image height in pixels (v=).
    pub src_height: u32,
    /// Display columns (c=).
    pub columns: u32,
    /// Display rows (r=).
    pub rows: u32,
    /// X offset within cell (X=).
    pub x_offset: u32,
    /// Y offset within cell (Y=).
    pub y_offset: u32,
    /// Z-index for layering (z=).
    pub z_index: i32,
    /// Whether more chunks follow (m=1).
    pub more_chunks: bool,
    /// Quiet mode: 0=normal, 1=suppress OK, 2=suppress all (q=).
    pub quiet: u8,
    /// Delete specification (d=).
    pub delete: Option<KittyGraphicsDelete>,
    /// The base64-encoded payload data.
    pub payload: Vec<u8>,
    /// Frame gap in milliseconds (z= in animation context).
    /// Positive: delay before next frame. Negative: gapless (skipped) frame.
    pub frame_gap: i32,
    /// Background frame number (c= in animation context, 1-based).
    pub background_frame: u32,
    /// Frame to edit (r= in animation context, 1-based).
    pub edit_frame: u32,
    /// Animation state (s= in animation control: 1=stop, 2=loading, 3=loop).
    pub anim_state: u8,
    /// Loop count (v= in animation control: 0=ignored, 1=infinite, n=loop n-1 times).
    pub loop_count: u32,
    /// Composition mode (X=1 means replacement, default 0 means alpha blend).
    pub composition_mode: u8,
    /// Background fill color as 32-bit RGBA (Y= in animation context).
    pub background_color: u32,
}

/// Underline style variants (SGR 4:x).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnderlineStyle {
    /// SGR 4 or 4:1 — single straight underline.
    Single,
    /// SGR 4:2 — double underline.
    Double,
    /// SGR 4:3 — curly/wavy underline.
    Curly,
    /// SGR 4:4 — dotted underline.
    Dotted,
    /// SGR 4:5 — dashed underline.
    Dashed,
}

/// SGR (Select Graphic Rendition) attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attribute {
    Reset,
    Bold,
    Dim,
    Italic,
    Underline(UnderlineStyle),
    BlinkSlow,
    BlinkFast,
    Inverse,
    Hidden,
    Strikethrough,
    NoBold,
    NormalIntensity,
    NoItalic,
    NoUnderline,
    NoBlink,
    NoInverse,
    NoHidden,
    NoStrikethrough,
    Foreground(Color),
    Background(Color),
    UnderlineColor(Color),
    DefaultForeground,
    DefaultBackground,
    DefaultUnderlineColor,
}

/// Terminal color values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Color {
    /// Named ANSI color (0-7).
    Named(u8),
    /// Bright ANSI color (8-15).
    BrightNamed(u8),
    /// 256-color palette index.
    Indexed(u8),
    /// 24-bit RGB.
    Rgb(u8, u8, u8),
}

/// Character set designation index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharsetIndex {
    G0,
    G1,
    G2,
    G3,
}

/// Mode for EraseInDisplay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearMode {
    /// Erase from cursor to end of display.
    Below,
    /// Erase from start of display to cursor.
    Above,
    /// Erase entire display.
    All,
    /// Erase scrollback buffer.
    Saved,
}

/// Mode for EraseInLine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineClearMode {
    /// Erase from cursor to end of line.
    Right,
    /// Erase from start of line to cursor.
    Left,
    /// Erase entire line.
    All,
}

/// OSC 133 prompt/command markers for shell integration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptMark {
    /// Prompt start (A).
    PromptStart,
    /// Prompt end / command input start (B).
    PromptEnd,
    /// Command execution start (C).
    CommandStart,
    /// Command finished with exit code (D).
    CommandEnd(Option<i32>),
}

/// Mode for tab clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabulationClearMode {
    /// Clear tab stop at current position.
    Current,
    /// Clear all tab stops.
    All,
}
