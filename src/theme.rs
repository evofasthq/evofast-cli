use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders};

// Dark terminal surface, monochrome ink, and a white signal accent. No green
// wash: the only colour left is status amber/red.
pub const BG: Color = Color::Rgb(11, 13, 12);
pub const SURFACE: Color = Color::Rgb(19, 22, 20);
pub const INK: Color = Color::Rgb(11, 13, 12);
pub const BORDER: Color = Color::Rgb(45, 51, 46);
pub const ACCENT: Color = Color::Rgb(245, 247, 242);
pub const ACCENT_DIM: Color = Color::Rgb(148, 156, 149);
pub const ACCENT_DEEP: Color = Color::Rgb(210, 216, 209);
pub const TEXT: Color = Color::Rgb(245, 247, 242);
pub const MUTED: Color = Color::Rgb(154, 163, 155);
pub const DIM: Color = Color::Rgb(105, 114, 106);
pub const OK: Color = Color::Rgb(232, 237, 230);
pub const WARN: Color = Color::Rgb(224, 190, 92);
pub const ERROR: Color = Color::Rgb(226, 112, 96);

pub fn base() -> Style {
    Style::default().fg(TEXT).bg(BG)
}

pub fn panel(title: &str) -> Block<'_> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .title(title)
        .title_style(
            Style::default()
                .fg(ACCENT_DEEP)
                .add_modifier(Modifier::BOLD),
        )
        .style(Style::default().bg(SURFACE))
}

pub fn plain_panel() -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(SURFACE))
}

pub fn accent() -> Style {
    Style::default().fg(ACCENT)
}

pub fn accent_bold() -> Style {
    Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
}

pub fn text_bold() -> Style {
    Style::default().fg(TEXT).add_modifier(Modifier::BOLD)
}

pub fn selected() -> Style {
    Style::default()
        .fg(INK)
        .bg(ACCENT)
        .add_modifier(Modifier::BOLD)
}

pub fn status_ok() -> Style {
    Style::default().fg(OK)
}

pub fn status_warn() -> Style {
    Style::default().fg(WARN)
}

pub fn status_error() -> Style {
    Style::default().fg(ERROR)
}

/// Dim grey to white. The mark stays readable on the dark surface and only its
/// moving crest reaches the full white accent.
pub fn ramp(fraction: f32) -> Color {
    let t = ((fraction - 0.45) / 0.55).clamp(0.0, 1.0);
    let (r1, g1, b1) = (105_u8, 114_u8, 106_u8);
    let (r2, g2, b2) = (245_u8, 247_u8, 242_u8);
    Color::Rgb(
        (r1 as f32 + (r2 as f32 - r1 as f32) * t) as u8,
        (g1 as f32 + (g2 as f32 - g1 as f32) * t) as u8,
        (b1 as f32 + (b2 as f32 - b1 as f32) * t) as u8,
    )
}
