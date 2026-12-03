//! Braille renderings of the Evofast mark, generated from
//! `evofast/landing/public/logo-black-256.png` by sampling its alpha channel
//! into 2×4 Braille dot cells. `EVOFAST_ASCII=1` selects the ASCII fallback for
//! consoles whose font has no Braille coverage.

pub const HERO: &[&str] = &[
    "⠭⣴⣀⠀⠀⠀⠀⠀⠀⠀⣀⣠⣰⣰⣰⣰⣰⣀⡀⠀⠀⠀⠀⠀",
    "⠀⠃⠏⠿⣼⣐⡀⠠⢼⠿⠏⠃⠃⠀⠀⠂⠃⠋⠯⢽⣴⠀⠀⠀",
    "⠂⢽⣴⣐⡂⠋⠯⢽⣴⣀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣠⣸⣔⠀",
    "⠀⠀⠂⠋⠯⢽⣴⣐⡃⠏⢿⣴⡀⠀⠀⠀⠀⢀⣸⡾⠇⠂⢿⡔",
    "⠀⠀⠊⠽⣼⣰⣒⣋⢿⣼⡀⢯⣽⠀⠀⣠⣸⠟⠁⠀⠀⠀⢪⣿",
    "⠀⠀⠀⠀⠪⣿⡋⠯⢿⣿⣵⣿⢕⣸⡾⠇⠁⠀⠀⠀⠀⠀⣺⡗",
    "⠀⠀⠀⠀⠀⠫⣽⡀⠀⣿⣿⣿⠿⠇⠀⠀⠀⠀⠀⠀⢀⣺⡿⠀",
    "⠀⠀⠀⠀⠀⠀⠋⢿⣾⣿⠟⠁⠀⠀⠀⠀⠀⠀⣀⣸⡿⠇⠀⠀",
    "⠀⠀⠀⠀⠀⠀⠀⠀⠂⠁⠮⠽⢼⣼⣼⣼⠾⠿⠏⠃⠀⠀⠀⠀",
];

pub const WIDE: &[&str] = &[
    "⢽⣴⣀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⣀⣀⣀⣀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀",
    "⠂⠯⣿⣽⣴⣐⡀⠀⠀⠀⠀⠀⠀⠀⠀⣀⣰⣼⣼⣿⣿⣿⣿⣿⣿⣿⣿⣿⣽⣼⣴⣐⡀⠀⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠂⠏⢿⣿⣿⣼⣰⡀⠀⠀⢀⣸⣾⣿⡿⠟⠇⠃⠀⠀⠀⠀⠀⠀⠀⠂⠃⠏⠿⣿⣿⣼⣐⠀⠀⠀⠀⠀",
    "⠀⣐⡀⠀⠀⠂⠋⠿⣿⣿⣽⣰⡀⠃⠏⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠂⠋⠿⠇⠀⠀⠀⠀⠀",
    "⠀⠊⢿⣿⣼⣰⡀⠀⠀⠋⠯⢿⣿⣿⣴⣐⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣠⣾⣿⣔⠀⠀",
    "⠀⠀⠀⠋⠿⣿⣿⣽⣴⣐⡀⠀⠃⠏⢿⣿⣿⣼⣐⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⣸⣾⡿⠇⢿⣿⣕⠀",
    "⠀⠀⠀⠀⠀⠀⠃⠏⠿⣿⣿⣽⣰⣀⡀⠂⠏⢿⣿⣽⣐⠀⠀⠀⠀⠀⠀⠀⠀⣀⣸⣿⠿⠇⠀⠀⠂⣿⣿⡐",
    "⠀⠀⠀⠂⢿⣼⣰⣐⣀⠀⠃⠏⢿⣿⣿⣴⡀⠀⠫⣿⣿⡐⠀⠀⠀⠀⠀⣠⣾⣿⠟⠁⠀⠀⠀⠀⠀⢪⣿⣽",
    "⠀⠀⠀⠀⠀⠋⠿⣿⣿⣿⣼⣴⣐⣂⢯⣿⣿⡐⢀⣿⣿⡕⠀⠀⢀⣸⣾⣿⠟⠁⠀⠀⠀⠀⠀⠀⠀⢪⣿⣿",
    "⠀⠀⠀⠀⠀⠀⠀⠪⣿⣿⡏⠯⢿⣿⣿⣿⣿⣵⣺⣿⡿⠀⣠⣼⣿⡿⠇⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀⣾⣿⡗",
    "⠀⠀⠀⠀⠀⠀⠀⠀⢿⣿⣵⠀⠀⠂⢯⣿⣿⣿⣿⣿⣡⣾⣿⡿⠇⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣨⣿⣿⠁",
    "⠀⠀⠀⠀⠀⠀⠀⠀⠂⢿⣿⣵⠀⠀⠂⣿⣿⣿⣿⣿⣿⡿⠇⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣨⣿⣿⠅⠀",
    "⠀⠀⠀⠀⠀⠀⠀⠀⠀⠂⢯⣿⣽⣐⣺⣿⣿⣿⣿⠟⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⣠⣾⣿⡿⠁⠀⠀",
    "⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠋⢿⣿⣿⣿⣿⠟⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⢀⣰⣾⣿⡿⠇⠀⠀⠀⠀",
    "⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠃⠯⠇⢁⣩⣰⣐⣀⣀⣀⣀⣀⣠⣰⣼⣾⣿⡿⠿⠇⠀⠀⠀⠀⠀⠀",
    "⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠀⠂⠋⠏⠿⠿⢿⣿⣿⣿⡿⠿⠿⠏⠇⠁⠀⠀⠀⠀⠀⠀⠀⠀⠀",
];

pub const COMPACT: &[&str] = &[
    "⠩⢴⣐⠀⢀⣰⠸⠜⠌⠼⠰⣐⠀⠀",
    "⠈⠴⣒⣋⠬⢰⣀⠀⠀⠀⠀⣢⠼⡐",
    "⠀⠈⢴⣳⣏⣴⢫⡔⢀⡸⠆⠁⠀⣿",
    "⠀⠀⠂⢽⡂⣿⣿⠞⠃⠀⠀⠀⣨⠗",
    "⠀⠀⠀⠀⠋⠏⢱⣰⣰⣰⠸⠎⠁⠀",
];

pub const ASCII_COMPACT: &[&str] = &[
    "###  #     #",
    "  ## #      #",
    "   #####  #  #",
    "   # ##     #",
    "    ###### #",
];

pub const ASCII: &[&str] = &[
    "##         #######      ",
    "  ####  ###      ####   ",
    " ### ####            #  ",
    "   ##### ###      ### # ",
    "   ####### ##   ##    ##",
    "     ####### ###      ##",
    "     ##  ####        ## ",
    "       ####        ###  ",
    "           ########     ",
];

static ASCII_MODE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var_os("EVOFAST_ASCII").is_some());

pub fn ascii_mode() -> bool {
    *ASCII_MODE
}

/// Largest mark that fits the box. Braille cells are one column wide, so the
/// width check is a plain char count.
pub fn art_fit(width: u16, height: u16) -> (&'static [&'static str], bool) {
    if ascii_mode() {
        if ASCII.len() as u16 <= height && 24 <= width {
            return (ASCII, true);
        }
        return (ASCII_COMPACT, true);
    }
    for art in [WIDE, HERO, COMPACT] {
        let fits_width = art.first().map(|line| line.chars().count()).unwrap_or(0) as u16 <= width;
        if fits_width && art.len() as u16 <= height {
            return (art, false);
        }
    }
    (COMPACT, false)
}

pub fn spinner_frame(tick: u64) -> &'static str {
    const FANCY: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
    const FALLBACK: [&str; 4] = ["|", "/", "-", "\\"];
    if ascii_mode() {
        FALLBACK[(tick as usize) % FALLBACK.len()]
    } else {
        FANCY[(tick as usize) % FANCY.len()]
    }
}

pub fn pulse_glyph(tick: u64, index: usize) -> &'static str {
    const FANCY: [&str; 4] = ["·", "•", "●", "•"];
    const FALLBACK: [&str; 4] = [".", "o", "O", "o"];
    if ascii_mode() {
        FALLBACK[(tick as usize + index * 2) % FALLBACK.len()]
    } else {
        FANCY[(tick as usize + index * 2) % FANCY.len()]
    }
}
