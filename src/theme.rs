use crate::icons;
use crate::settings::IconMode;
use gtk::prelude::ObjectExt;
use gtk::{gdk, CssProvider};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU8, Ordering};
use std::sync::Mutex;

/// Preset palet warna dari Monolith (utama: Nord & Nord Light, plus Tokyo & Mocha).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeId {
    #[default]
    Nord,
    NordLight,
    Tokyo,
    Mocha,
    ForestSage,
    Cinnamon,
    SummerPastel,
    AiryBlue,
    RosePink,
    SunsetGlow,
    CyberNeon,
    OceanDeep,
    LavenderMist,
    EmeraldNight,
    GruvboxDark,
    Dracula,
    Everforest,
    SolarizedDark,
    CreamLatte,
    MintBreeze,
    SlateAmber,
    Wallpaper,
}

impl ThemeId {
    pub const ALL: [ThemeId; 22] = [
        ThemeId::Nord,
        ThemeId::NordLight,
        ThemeId::Tokyo,
        ThemeId::Mocha,
        ThemeId::ForestSage,
        ThemeId::Cinnamon,
        ThemeId::SummerPastel,
        ThemeId::AiryBlue,
        ThemeId::RosePink,
        ThemeId::SunsetGlow,
        ThemeId::CyberNeon,
        ThemeId::OceanDeep,
        ThemeId::LavenderMist,
        ThemeId::EmeraldNight,
        ThemeId::GruvboxDark,
        ThemeId::Dracula,
        ThemeId::Everforest,
        ThemeId::SolarizedDark,
        ThemeId::CreamLatte,
        ThemeId::MintBreeze,
        ThemeId::SlateAmber,
        ThemeId::Wallpaper,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Nord => "Nord",
            Self::NordLight => "Nord Light",
            Self::Tokyo => "Tokyo",
            Self::Mocha => "Mocha",
            Self::ForestSage => "Forest Sage",
            Self::Cinnamon => "Cinnamon",
            Self::SummerPastel => "Summer Pastel",
            Self::AiryBlue => "Airy Blue",
            Self::RosePink => "Rose Pink",
            Self::SunsetGlow => "Sunset Glow",
            Self::CyberNeon => "Cyber Neon",
            Self::OceanDeep => "Ocean Deep",
            Self::LavenderMist => "Lavender Mist",
            Self::EmeraldNight => "Emerald Night",
            Self::GruvboxDark => "Gruvbox Dark",
            Self::Dracula => "Dracula",
            Self::Everforest => "Everforest",
            Self::SolarizedDark => "Solarized Dark",
            Self::CreamLatte => "Cream Latte",
            Self::MintBreeze => "Mint Breeze",
            Self::SlateAmber => "Slate Amber",
            Self::Wallpaper => "Matugen / Wallpaper",
        }
    }

    pub fn is_dark(self) -> bool {
        if self == Self::Wallpaper {
            return DYNAMIC_IS_DARK.load(Ordering::Relaxed);
        }
        !matches!(
            self,
            Self::NordLight | Self::AiryBlue | Self::CreamLatte | Self::MintBreeze
        )
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::Nord => 0,
            Self::NordLight => 1,
            Self::Tokyo => 2,
            Self::Mocha => 3,
            Self::ForestSage => 4,
            Self::Cinnamon => 5,
            Self::SummerPastel => 6,
            Self::AiryBlue => 7,
            Self::RosePink => 8,
            Self::SunsetGlow => 9,
            Self::CyberNeon => 10,
            Self::OceanDeep => 11,
            Self::LavenderMist => 12,
            Self::EmeraldNight => 13,
            Self::GruvboxDark => 14,
            Self::Dracula => 15,
            Self::Everforest => 16,
            Self::SolarizedDark => 17,
            Self::CreamLatte => 18,
            Self::MintBreeze => 19,
            Self::SlateAmber => 21,
            Self::Wallpaper => 20,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::NordLight,
            2 => Self::Tokyo,
            3 => Self::Mocha,
            4 => Self::ForestSage,
            5 => Self::Cinnamon,
            6 => Self::SummerPastel,
            7 => Self::AiryBlue,
            8 => Self::RosePink,
            9 => Self::SunsetGlow,
            10 => Self::CyberNeon,
            11 => Self::OceanDeep,
            12 => Self::LavenderMist,
            13 => Self::EmeraldNight,
            14 => Self::GruvboxDark,
            15 => Self::Dracula,
            16 => Self::Everforest,
            17 => Self::SolarizedDark,
            18 => Self::CreamLatte,
            19 => Self::MintBreeze,
            21 => Self::SlateAmber,
            20 => Self::Wallpaper,
            _ => Self::Nord,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: &'static str,
    pub surface: &'static str,
    pub surface_hover: &'static str,
    pub surface_active: &'static str,
    pub border: &'static str,
    pub text: &'static str,
    pub subtext: &'static str,
    pub muted: &'static str,
    pub dim: &'static str,
    pub accent: &'static str,
    pub accent_hover: &'static str,
    pub on_accent: &'static str,
    pub frost: &'static str,
    pub blue: &'static str,
    pub green: &'static str,
    pub yellow: &'static str,
    pub mauve: &'static str,
    pub red: &'static str,
    pub teal: &'static str,
    pub drift_bg: &'static str,
    pub drift_border: &'static str,
    pub tile_bg: &'static str,
    pub tile_border: &'static str,
    pub float_bg: &'static str,
    pub float_border: &'static str,
}

impl Palette {
    pub fn of(id: ThemeId) -> Self {
        match id {
            ThemeId::Wallpaper => DYNAMIC_PALETTE
                .lock()
                .ok()
                .and_then(|g| *g)
                .unwrap_or_else(|| Palette::of(ThemeId::Nord)),
            // Monolith Nord (Polar Night + Frost + Aurora, tanpa putih polos #ffffff)
            ThemeId::Nord => Self {
                bg: "#242933",
                surface: "#2e3440",
                surface_hover: "#3b4252",
                surface_active: "#354152",
                border: "#3b4252",
                text: "#d8dee9",
                subtext: "#c8d0de",
                muted: "#8a99ad",
                dim: "#606c80",
                accent: "#88c0d0",
                accent_hover: "#8fbcbb",
                on_accent: "#242933",
                frost: "#88c0d0",
                blue: "#81a1c1",
                green: "#a3be8c",
                yellow: "#ebcb8b",
                mauve: "#b48ead",
                red: "#bf616a",
                teal: "#8fbcbb",
                drift_bg: "rgba(136, 192, 208, 0.14)",
                drift_border: "rgba(136, 192, 208, 0.34)",
                tile_bg: "rgba(163, 190, 140, 0.14)",
                tile_border: "rgba(163, 190, 140, 0.34)",
                float_bg: "rgba(235, 203, 139, 0.14)",
                float_border: "rgba(235, 203, 139, 0.34)",
            },
            ThemeId::SlateAmber => Self {
                bg: "#0f172a",
                surface: "#1e293b",
                surface_hover: "#334155",
                surface_active: "#2b3a52",
                border: "#334155",
                text: "#d8dee9",
                subtext: "#c8d0de",
                muted: "#8a99ad",
                dim: "#606c80",
                accent: "#f59e0b",
                accent_hover: "#fbbf24",
                on_accent: "#0f172a",
                frost: "#f59e0b",
                blue: "#81a1c1",
                green: "#a3be8c",
                yellow: "#ebcb8b",
                mauve: "#b48ead",
                red: "#bf616a",
                teal: "#fbbf24",
                drift_bg: "rgba(245, 158, 11, 0.14)",
                drift_border: "rgba(245, 158, 11, 0.34)",
                tile_bg: "rgba(163, 190, 140, 0.14)",
                tile_border: "rgba(163, 190, 140, 0.34)",
                float_bg: "rgba(245, 158, 11, 0.14)",
                float_border: "rgba(245, 158, 11, 0.34)",
            },
            // Nord Light (Snow Storm lembut tanpa putih menyilaukan + Polar Night ink)
            ThemeId::NordLight => Self {
                bg: "#e5e9f0",
                surface: "#d8dee9",
                surface_hover: "#cbd3e1",
                surface_active: "#c4d1e3",
                border: "#c2cad8",
                text: "#2e3440",
                subtext: "#3b4252",
                muted: "#4c566a",
                dim: "#7b88a1",
                accent: "#5e81ac",
                accent_hover: "#4c6f9b",
                on_accent: "#eceff4",
                frost: "#5e81ac",
                blue: "#5e81ac",
                green: "#4f7a53",
                yellow: "#9e772b",
                mauve: "#7c5877",
                red: "#a5424c",
                teal: "#4c8085",
                drift_bg: "rgba(94, 129, 172, 0.15)",
                drift_border: "rgba(94, 129, 172, 0.36)",
                tile_bg: "rgba(79, 122, 83, 0.15)",
                tile_border: "rgba(79, 122, 83, 0.36)",
                float_bg: "rgba(158, 119, 43, 0.15)",
                float_border: "rgba(158, 119, 43, 0.36)",
            },
            // Monolith Tokyo (Tokyo Night)
            ThemeId::Tokyo => Self {
                bg: "#16161e",
                surface: "#1f2335",
                surface_hover: "#292e42",
                surface_active: "#283457",
                border: "#292e42",
                text: "#c0caf5",
                subtext: "#a9b1d6",
                muted: "#737aa2",
                dim: "#414868",
                accent: "#7aa2f7",
                accent_hover: "#7dcfff",
                on_accent: "#15161e",
                frost: "#7dcfff",
                blue: "#7aa2f7",
                green: "#9ece6a",
                yellow: "#e0af68",
                mauve: "#bb9af7",
                red: "#f7768e",
                teal: "#2ac3de",
                drift_bg: "rgba(125, 207, 255, 0.14)",
                drift_border: "rgba(125, 207, 255, 0.34)",
                tile_bg: "rgba(158, 206, 106, 0.14)",
                tile_border: "rgba(158, 206, 106, 0.34)",
                float_bg: "rgba(224, 175, 104, 0.14)",
                float_border: "rgba(224, 175, 104, 0.34)",
            },
            // Monolith Mocha (Catppuccin Mocha)
            ThemeId::Mocha => Self {
                bg: "#181825",
                surface: "#242536",
                surface_hover: "#313244",
                surface_active: "#2b3048",
                border: "#313244",
                text: "#cdd6f4",
                subtext: "#bac2de",
                muted: "#8c92ae",
                dim: "#585b70",
                accent: "#89b4fa",
                accent_hover: "#b4befe",
                on_accent: "#11111b",
                frost: "#74c7ec",
                blue: "#89b4fa",
                green: "#a6e3a1",
                yellow: "#f9e2af",
                mauve: "#cba6f7",
                red: "#f38ba8",
                teal: "#94e2d5",
                drift_bg: "rgba(116, 199, 236, 0.14)",
                drift_border: "rgba(116, 199, 236, 0.34)",
                tile_bg: "rgba(166, 227, 161, 0.14)",
                tile_border: "rgba(166, 227, 161, 0.34)",
                float_bg: "rgba(249, 226, 175, 0.14)",
                float_border: "rgba(249, 226, 175, 0.34)",
            },
            // Coolors Trending — Pastel Dreamland / Earth (#CCD5AE, #E9EDC9, #FEFAE0, #FAEDCD, #D4A373)
            ThemeId::ForestSage => Self {
                bg: "#1b1f19",
                surface: "#242a21",
                surface_hover: "#2f372b",
                surface_active: "#34402f",
                border: "#384234",
                text: "#fefae0",
                subtext: "#e9edc9",
                muted: "#a9b394",
                dim: "#6b755b",
                accent: "#ccd5ae",
                accent_hover: "#d9e1be",
                on_accent: "#1b1f19",
                frost: "#ccd5ae",
                blue: "#9cb89f",
                green: "#ccd5ae",
                yellow: "#faedcd",
                mauve: "#d4a373",
                red: "#d1836d",
                teal: "#b7c9a1",
                drift_bg: "rgba(204, 213, 174, 0.14)",
                drift_border: "rgba(204, 213, 174, 0.34)",
                tile_bg: "rgba(233, 237, 201, 0.14)",
                tile_border: "rgba(233, 237, 201, 0.32)",
                float_bg: "rgba(212, 163, 115, 0.15)",
                float_border: "rgba(212, 163, 115, 0.35)",
            },
            // Coolors Trending — Cozy Cinnamon Latte (#EDE0D4, #E6CCB2, #DDB892, #B08968, #7F5539)
            ThemeId::Cinnamon => Self {
                bg: "#1f1713",
                surface: "#2a201a",
                surface_hover: "#372921",
                surface_active: "#413026",
                border: "#443228",
                text: "#ede0d4",
                subtext: "#e6ccb2",
                muted: "#b08968",
                dim: "#7f5539",
                accent: "#ddb892",
                accent_hover: "#e6ccb2",
                on_accent: "#1f1713",
                frost: "#e6ccb2",
                blue: "#b08968",
                green: "#b8b992",
                yellow: "#ddb892",
                mauve: "#c9967a",
                red: "#c87562",
                teal: "#a8a38d",
                drift_bg: "rgba(221, 184, 146, 0.14)",
                drift_border: "rgba(221, 184, 146, 0.34)",
                tile_bg: "rgba(184, 185, 146, 0.14)",
                tile_border: "rgba(184, 185, 146, 0.32)",
                float_bg: "rgba(176, 137, 104, 0.16)",
                float_border: "rgba(176, 137, 104, 0.36)",
            },
            // Coolors Trending — Refreshing Summer Fun (#CDB4DB, #FFC8DD, #FFAFCC, #BDE0FE, #A2D2FF)
            ThemeId::SummerPastel => Self {
                bg: "#1b1826",
                surface: "#242033",
                surface_hover: "#302b43",
                surface_active: "#37314e",
                border: "#3b3453",
                text: "#f0eaf7",
                subtext: "#dcd4ea",
                muted: "#9d93b8",
                dim: "#685f82",
                accent: "#a2d2ff",
                accent_hover: "#bde0fe",
                on_accent: "#1b1826",
                frost: "#bde0fe",
                blue: "#a2d2ff",
                green: "#b8e0c9",
                yellow: "#ffe0a3",
                mauve: "#cdb4db",
                red: "#ffafcc",
                teal: "#bde0fe",
                drift_bg: "rgba(162, 210, 255, 0.14)",
                drift_border: "rgba(162, 210, 255, 0.34)",
                tile_bg: "rgba(205, 180, 219, 0.14)",
                tile_border: "rgba(205, 180, 219, 0.34)",
                float_bg: "rgba(255, 175, 204, 0.14)",
                float_border: "rgba(255, 175, 204, 0.34)",
            },
            // Coolors Trending — Airy Blue Delight (#F8F9FB, #E1ECF7, #AECBEB, #83B0E1, #71A5DE)
            ThemeId::AiryBlue => Self {
                bg: "#f2f5fa",
                surface: "#e1ecf7",
                surface_hover: "#d2e2f2",
                surface_active: "#c4d9ef",
                border: "#aecbeb",
                text: "#1e2a3a",
                subtext: "#33465d",
                muted: "#556a84",
                dim: "#8296ae",
                accent: "#4a84c4",
                accent_hover: "#3b72af",
                on_accent: "#f8f9fb",
                frost: "#71a5de",
                blue: "#71a5de",
                green: "#4f8a6e",
                yellow: "#a87e32",
                mauve: "#7c6ea6",
                red: "#c25264",
                teal: "#4f8fa3",
                drift_bg: "rgba(113, 165, 222, 0.18)",
                drift_border: "rgba(113, 165, 222, 0.42)",
                tile_bg: "rgba(79, 138, 110, 0.16)",
                tile_border: "rgba(79, 138, 110, 0.36)",
                float_bg: "rgba(168, 126, 50, 0.15)",
                float_border: "rgba(168, 126, 50, 0.35)",
            },
            // 9. Coolors — Soft Pink Delight
            ThemeId::RosePink => Self {
                bg: "#1e161b",
                surface: "#291e24",
                surface_hover: "#35262e",
                surface_active: "#3f2c36",
                border: "#44303a",
                text: "#ffe5ec",
                subtext: "#f5d0da",
                muted: "#b58e9b",
                dim: "#7d5d68",
                accent: "#ff8fab",
                accent_hover: "#ffb3c6",
                on_accent: "#1e161b",
                frost: "#ffc2d1",
                blue: "#d6a4c8",
                green: "#a9d6b8",
                yellow: "#ffd6a5",
                mauve: "#e5a3c4",
                red: "#fb6f92",
                teal: "#b8dce0",
                drift_bg: "rgba(255, 143, 171, 0.14)",
                drift_border: "rgba(255, 143, 171, 0.34)",
                tile_bg: "rgba(169, 214, 184, 0.14)",
                tile_border: "rgba(169, 214, 184, 0.32)",
                float_bg: "rgba(255, 214, 165, 0.14)",
                float_border: "rgba(255, 214, 165, 0.32)",
            },
            // 10. Coolors — Sunset Glow
            ThemeId::SunsetGlow => Self {
                bg: "#1c1518",
                surface: "#281e22",
                surface_hover: "#34272c",
                surface_active: "#3e2d31",
                border: "#443034",
                text: "#fff1e6",
                subtext: "#f0d5c4",
                muted: "#b59283",
                dim: "#7b5e54",
                accent: "#ff9f68",
                accent_hover: "#ffbe8f",
                on_accent: "#1c1518",
                frost: "#ffd166",
                blue: "#9ea7e8",
                green: "#a7d49b",
                yellow: "#ffbe0b",
                mauve: "#ff7096",
                red: "#ff4d6d",
                teal: "#7cc6b8",
                drift_bg: "rgba(255, 159, 104, 0.15)",
                drift_border: "rgba(255, 159, 104, 0.35)",
                tile_bg: "rgba(167, 212, 155, 0.14)",
                tile_border: "rgba(167, 212, 155, 0.32)",
                float_bg: "rgba(255, 190, 11, 0.14)",
                float_border: "rgba(255, 190, 11, 0.34)",
            },
            // 11. Coolors — Cyber Neon
            ThemeId::CyberNeon => Self {
                bg: "#11101d",
                surface: "#1a182b",
                surface_hover: "#24213b",
                surface_active: "#2b2647",
                border: "#302b52",
                text: "#eef2ff",
                subtext: "#cbd5f5",
                muted: "#898eb8",
                dim: "#55587c",
                accent: "#00f5d4",
                accent_hover: "#5efbe4",
                on_accent: "#11101d",
                frost: "#00bbf9",
                blue: "#4ea8de",
                green: "#00f5d4",
                yellow: "#fee440",
                mauve: "#f15bb5",
                red: "#ff5c8a",
                teal: "#00e0c6",
                drift_bg: "rgba(0, 245, 212, 0.14)",
                drift_border: "rgba(0, 245, 212, 0.34)",
                tile_bg: "rgba(155, 93, 229, 0.16)",
                tile_border: "rgba(155, 93, 229, 0.36)",
                float_bg: "rgba(254, 228, 64, 0.14)",
                float_border: "rgba(254, 228, 64, 0.34)",
            },
            // 12. Coolors — Ocean Deep
            ThemeId::OceanDeep => Self {
                bg: "#0e1924",
                surface: "#152433",
                surface_hover: "#1e3246",
                surface_active: "#233c54",
                border: "#254057",
                text: "#e2f1f8",
                subtext: "#bfe2f0",
                muted: "#7da8be",
                dim: "#4c7286",
                accent: "#48cae4",
                accent_hover: "#90e0ef",
                on_accent: "#0e1924",
                frost: "#90e0ef",
                blue: "#00b4d8",
                green: "#72d6b4",
                yellow: "#ffd166",
                mauve: "#99a8e8",
                red: "#f07178",
                teal: "#48cae4",
                drift_bg: "rgba(72, 202, 228, 0.14)",
                drift_border: "rgba(72, 202, 228, 0.34)",
                tile_bg: "rgba(114, 214, 180, 0.14)",
                tile_border: "rgba(114, 214, 180, 0.32)",
                float_bg: "rgba(255, 209, 102, 0.14)",
                float_border: "rgba(255, 209, 102, 0.32)",
            },
            // 13. Coolors — Lavender Mist
            ThemeId::LavenderMist => Self {
                bg: "#181624",
                surface: "#232033",
                surface_hover: "#2e2a42",
                surface_active: "#37314f",
                border: "#3c3556",
                text: "#f8f7ff",
                subtext: "#dfd8fb",
                muted: "#9e96bf",
                dim: "#68608a",
                accent: "#b8b8ff",
                accent_hover: "#d2d2ff",
                on_accent: "#181624",
                frost: "#c4c4ff",
                blue: "#9381ff",
                green: "#a9e0c2",
                yellow: "#ffd8be",
                mauve: "#c792ea",
                red: "#f28fad",
                teal: "#9dd9d2",
                drift_bg: "rgba(184, 184, 255, 0.14)",
                drift_border: "rgba(184, 184, 255, 0.34)",
                tile_bg: "rgba(169, 224, 194, 0.14)",
                tile_border: "rgba(169, 224, 194, 0.32)",
                float_bg: "rgba(255, 216, 190, 0.14)",
                float_border: "rgba(255, 216, 190, 0.32)",
            },
            // 14. Coolors — Emerald Night
            ThemeId::EmeraldNight => Self {
                bg: "#121b17",
                surface: "#1a2621",
                surface_hover: "#23342d",
                surface_active: "#293e35",
                border: "#2d453b",
                text: "#e6f5ed",
                subtext: "#c6e6d5",
                muted: "#84ab98",
                dim: "#527364",
                accent: "#52b788",
                accent_hover: "#74c69d",
                on_accent: "#121b17",
                frost: "#95d5b2",
                blue: "#6fa8c9",
                green: "#74c69d",
                yellow: "#e9c46a",
                mauve: "#b8a1c9",
                red: "#e07a7a",
                teal: "#52b788",
                drift_bg: "rgba(82, 183, 136, 0.15)",
                drift_border: "rgba(82, 183, 136, 0.35)",
                tile_bg: "rgba(149, 213, 178, 0.14)",
                tile_border: "rgba(149, 213, 178, 0.32)",
                float_bg: "rgba(233, 196, 106, 0.14)",
                float_border: "rgba(233, 196, 106, 0.32)",
            },
            // 15. Classic — Gruvbox Dark
            ThemeId::GruvboxDark => Self {
                bg: "#1d2021",
                surface: "#282828",
                surface_hover: "#32302f",
                surface_active: "#3c3836",
                border: "#3c3836",
                text: "#ebdbb2",
                subtext: "#d5c4a1",
                muted: "#a89984",
                dim: "#665c54",
                accent: "#fabd2f",
                accent_hover: "#fe8019",
                on_accent: "#1d2021",
                frost: "#8ec07c",
                blue: "#83a598",
                green: "#b8bb26",
                yellow: "#fabd2f",
                mauve: "#d3869b",
                red: "#fb4934",
                teal: "#8ec07c",
                drift_bg: "rgba(250, 189, 47, 0.14)",
                drift_border: "rgba(250, 189, 47, 0.34)",
                tile_bg: "rgba(184, 187, 38, 0.14)",
                tile_border: "rgba(184, 187, 38, 0.34)",
                float_bg: "rgba(254, 128, 25, 0.14)",
                float_border: "rgba(254, 128, 25, 0.34)",
            },
            // 16. Classic — Dracula
            ThemeId::Dracula => Self {
                bg: "#1e1f29",
                surface: "#282a36",
                surface_hover: "#343746",
                surface_active: "#3d3f54",
                border: "#44475a",
                text: "#f8f8f2",
                subtext: "#e2e2dc",
                muted: "#9aa0c2",
                dim: "#6272a4",
                accent: "#bd93f9",
                accent_hover: "#ff79c6",
                on_accent: "#1e1f29",
                frost: "#8be9fd",
                blue: "#8be9fd",
                green: "#50fa7b",
                yellow: "#f1fa8c",
                mauve: "#ff79c6",
                red: "#ff5555",
                teal: "#8be9fd",
                drift_bg: "rgba(189, 147, 249, 0.14)",
                drift_border: "rgba(189, 147, 249, 0.34)",
                tile_bg: "rgba(80, 250, 123, 0.14)",
                tile_border: "rgba(80, 250, 123, 0.32)",
                float_bg: "rgba(241, 250, 140, 0.14)",
                float_border: "rgba(241, 250, 140, 0.32)",
            },
            // 17. Classic — Everforest
            ThemeId::Everforest => Self {
                bg: "#232a2e",
                surface: "#2d353b",
                surface_hover: "#343f44",
                surface_active: "#3d484d",
                border: "#424f54",
                text: "#d3c6aa",
                subtext: "#c2b59b",
                muted: "#859289",
                dim: "#5f6b64",
                accent: "#a7c080",
                accent_hover: "#b9cf95",
                on_accent: "#232a2e",
                frost: "#7fbbb3",
                blue: "#7fbbb3",
                green: "#a7c080",
                yellow: "#dbbc7f",
                mauve: "#d699b6",
                red: "#e67e80",
                teal: "#83c092",
                drift_bg: "rgba(167, 192, 128, 0.14)",
                drift_border: "rgba(167, 192, 128, 0.34)",
                tile_bg: "rgba(131, 192, 146, 0.14)",
                tile_border: "rgba(131, 192, 146, 0.34)",
                float_bg: "rgba(219, 188, 127, 0.14)",
                float_border: "rgba(219, 188, 127, 0.34)",
            },
            // 18. Classic — Solarized Dark
            ThemeId::SolarizedDark => Self {
                bg: "#00212b",
                surface: "#002b36",
                surface_hover: "#073642",
                surface_active: "#0c4250",
                border: "#154957",
                text: "#eee8d5",
                subtext: "#cbd3ce",
                muted: "#839496",
                dim: "#586e75",
                accent: "#2aa198",
                accent_hover: "#268bd2",
                on_accent: "#00212b",
                frost: "#268bd2",
                blue: "#268bd2",
                green: "#859900",
                yellow: "#b58900",
                mauve: "#6c71c4",
                red: "#dc322f",
                teal: "#2aa198",
                drift_bg: "rgba(42, 161, 152, 0.16)",
                drift_border: "rgba(42, 161, 152, 0.38)",
                tile_bg: "rgba(133, 153, 0, 0.16)",
                tile_border: "rgba(133, 153, 0, 0.36)",
                float_bg: "rgba(181, 137, 0, 0.16)",
                float_border: "rgba(181, 137, 0, 0.36)",
            },
            // 19. Coolors Light — Cream Latte
            ThemeId::CreamLatte => Self {
                bg: "#f7f1ea",
                surface: "#ede3d7",
                surface_hover: "#e3d6c7",
                surface_active: "#d8c7b3",
                border: "#d5c4b0",
                text: "#3a2d24",
                subtext: "#524034",
                muted: "#7a6252",
                dim: "#a38c7b",
                accent: "#9a6b48",
                accent_hover: "#7f5539",
                on_accent: "#fbf7f2",
                frost: "#8d6e63",
                blue: "#6e8898",
                green: "#5f7f5a",
                yellow: "#a87e2d",
                mauve: "#996973",
                red: "#b04e4e",
                teal: "#57807c",
                drift_bg: "rgba(154, 107, 72, 0.16)",
                drift_border: "rgba(154, 107, 72, 0.38)",
                tile_bg: "rgba(95, 127, 90, 0.15)",
                tile_border: "rgba(95, 127, 90, 0.35)",
                float_bg: "rgba(168, 126, 45, 0.15)",
                float_border: "rgba(168, 126, 45, 0.35)",
            },
            // 20. Coolors Light — Mint Breeze
            ThemeId::MintBreeze => Self {
                bg: "#eff7f3",
                surface: "#ddeee5",
                surface_hover: "#cde4d8",
                surface_active: "#bcdbc9",
                border: "#b4d6c4",
                text: "#1b3328",
                subtext: "#2c4c3d",
                muted: "#527866",
                dim: "#7fa392",
                accent: "#2d6a4f",
                accent_hover: "#1f513b",
                on_accent: "#f4fbf7",
                frost: "#40916c",
                blue: "#3e7fa3",
                green: "#40916c",
                yellow: "#a67c2c",
                mauve: "#7c5f8a",
                red: "#b54856",
                teal: "#2c827b",
                drift_bg: "rgba(45, 106, 79, 0.15)",
                drift_border: "rgba(45, 106, 79, 0.36)",
                tile_bg: "rgba(64, 145, 108, 0.16)",
                tile_border: "rgba(64, 145, 108, 0.36)",
                float_bg: "rgba(166, 124, 44, 0.15)",
                float_border: "rgba(166, 124, 44, 0.35)",
            },
        }
    }

    /// Variabel CSS standar W3C (`:root { --...: ...; }`) — bebas error LSP & native di GTK4.
    pub fn css_vars(&self) -> String {
        format!(
            ":root {{\n\
             \t--bg: {};\n\
             \t--surface: {};\n\
             \t--surface-hover: {};\n\
             \t--surface-active: {};\n\
             \t--border: {};\n\
             \t--text: {};\n\
             \t--subtext: {};\n\
             \t--muted: {};\n\
             \t--dim: {};\n\
             \t--accent: {};\n\
             \t--accent-hover: {};\n\
             \t--on-accent: {};\n\
             \t--frost: {};\n\
             \t--blue: {};\n\
             \t--green: {};\n\
             \t--yellow: {};\n\
             \t--mauve: {};\n\
             \t--red: {};\n\
             \t--teal: {};\n\
             \t--drift-bg: {};\n\
             \t--drift-border: {};\n\
             \t--tile-bg: {};\n\
             \t--tile-border: {};\n\
             \t--float-bg: {};\n\
             \t--float-border: {};\n\
             }}\n",
            self.bg,
            self.surface,
            self.surface_hover,
            self.surface_active,
            self.border,
            self.text,
            self.subtext,
            self.muted,
            self.dim,
            self.accent,
            self.accent_hover,
            self.on_accent,
            self.frost,
            self.blue,
            self.green,
            self.yellow,
            self.mauve,
            self.red,
            self.teal,
            self.drift_bg,
            self.drift_border,
            self.tile_bg,
            self.tile_border,
            self.float_bg,
            self.float_border,
        )
    }

    pub fn bg_rgb(&self) -> (f64, f64, f64) {
        parse_hex_rgb(self.bg)
    }

    pub fn accent_rgb(&self) -> (f64, f64, f64) {
        parse_hex_rgb(self.accent)
    }

    pub fn border_rgb(&self) -> (f64, f64, f64) {
        parse_hex_rgb(self.border)
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);
static CURRENT_ICON_MODE: AtomicU8 = AtomicU8::new(0);
static DYNAMIC_IS_DARK: AtomicBool = AtomicBool::new(true);
static DYNAMIC_PALETTE: Mutex<Option<Palette>> = Mutex::new(None);

pub fn set_dynamic_palette(pal: Palette, is_dark: bool) {
    DYNAMIC_IS_DARK.store(is_dark, Ordering::Relaxed);
    if let Ok(mut slot) = DYNAMIC_PALETTE.lock() {
        *slot = Some(pal);
    }
}

/// Selaraskan warna Umbriel (titlebar, tab bar, border, aksen) dengan palet
/// DawnShell aktif — termasuk palet matugen dari wallpaper. Umbriel
/// hot-reload config saat file berubah, jadi titlebar ikut berubah seketika
/// setiap ganti tema/wallpaper, tanpa restart compositor.
/// Hanya kunci warna yang ditulis; pengaturan lain di config.toml utuh.
pub fn sync_umbriel_colors(pal: &Palette) {
    let home = std::env::var("HOME").unwrap_or_default();
    if home.is_empty() {
        return;
    }
    let path = std::path::PathBuf::from(&home).join(".config/umbriel/config.toml");
    let Ok(original) = std::fs::read_to_string(&path) else {
        return;
    };
    let c = |hex: &str, alpha: &str| format!("{hex}{alpha}");
    // (section, key, value)
    let entries: Vec<(&str, &str, String)> = vec![
        ("colors", "accent_primary", c(pal.accent, "ff")),
        ("colors", "accent_secondary", c(pal.green, "ff")),
        ("colors", "background", c(pal.bg, "ff")),
        ("colors", "text_primary", c(pal.text, "ff")),
        ("colors", "text_muted", c(pal.muted, "ff")),
        ("colors", "error", c(pal.red, "ff")),
        ("colors", "warning", c(pal.yellow, "ff")),
        ("colors.border", "focused", c(pal.accent, "cc")),
        ("colors.border", "unfocused", c(pal.border, "ff")),
        ("colors.border", "outer", c(pal.bg, "ff")),
        ("colors.title_bar", "background", c(pal.surface, "ff")),
        ("colors.title_bar", "background_unfocused", c(pal.bg, "ff")),
        ("colors.title_bar", "text", c(pal.text, "ff")),
        ("colors.title_bar", "text_unfocused", c(pal.muted, "ff")),
        ("colors.title_bar", "close", c(pal.red, "ff")),
        ("colors.title_bar", "close_glyph", c(pal.bg, "ff")),
        ("colors.title_bar", "close_glyph_hover", c(pal.bg, "ff")),
        ("colors.title_bar", "maximize", c(pal.green, "ff")),
        ("colors.title_bar", "maximize_glyph", c(pal.bg, "ff")),
        ("colors.title_bar", "maximize_glyph_hover", c(pal.bg, "ff")),
        ("colors.title_bar", "minimize", c(pal.yellow, "ff")),
        ("colors.title_bar", "minimize_glyph", c(pal.bg, "ff")),
        ("colors.title_bar", "minimize_glyph_hover", c(pal.bg, "ff")),
        ("colors.tab_bar", "background", c(pal.bg, "ff")),
        ("colors.tab_bar", "active", c(pal.accent, "ff")),
        ("colors.tab_bar", "active_text", c(pal.on_accent, "ff")),
        (
            "colors.tab_bar",
            "active_unfocused",
            c(pal.surface_hover, "ff"),
        ),
        ("colors.tab_bar", "active_unfocused_text", c(pal.text, "ff")),
        ("colors.tab_bar", "text", c(pal.muted, "ff")),
        ("colors.tab_bar", "urgent", c(pal.red, "ff")),
        ("colors.tab_bar", "urgent_text", c(pal.bg, "ff")),
    ];
    let mut text = original.clone();
    for (section, key, value) in &entries {
        text = set_toml_key(&text, section, key, &format!("\"{value}\""));
    }
    if text != original {
        let tmp = path.with_extension("toml.dawnshell-tmp");
        if std::fs::write(&tmp, &text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Set `key = value` di dalam `[section]` TOML; buat section/kunci bila belum ada.
fn set_toml_key(text: &str, section: &str, key: &str, value: &str) -> String {
    let header = format!("[{section}]");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut in_section = false;
    let mut section_at: Option<usize> = None;
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_section = t == header;
            if in_section {
                section_at = Some(i);
            }
            continue;
        }
        if in_section {
            if let Some((k, _)) = t.split_once('=') {
                if k.trim() == key {
                    lines[i] = format!("{key} = {value}");
                    return lines.join("\n") + "\n";
                }
            }
        }
    }
    match section_at {
        Some(at) => lines.insert(at + 1, format!("{key} = {value}")),
        None => {
            lines.push(String::new());
            lines.push(header);
            lines.push(format!("{key} = {value}"));
        }
    }
    lines.join("\n") + "\n"
}

thread_local! {
    static PROVIDER: RefCell<Option<CssProvider>> = const { RefCell::new(None) };
    static REDRAW_HOOKS: RefCell<Vec<Box<dyn Fn()>>> = RefCell::new(Vec::new());
}

fn icon_mode_to_u8(mode: IconMode) -> u8 {
    match mode {
        IconMode::Custom => 0,
        IconMode::AppDefault => 1,
    }
}

fn icon_mode_from_u8(v: u8) -> IconMode {
    match v {
        1 => IconMode::AppDefault,
        _ => IconMode::Custom,
    }
}

pub fn current_id() -> ThemeId {
    ThemeId::from_u8(CURRENT.load(Ordering::Relaxed))
}

pub fn current_icon_mode() -> IconMode {
    icon_mode_from_u8(CURRENT_ICON_MODE.load(Ordering::Relaxed))
}

pub fn current_palette() -> Palette {
    Palette::of(current_id())
}

/// Daftarkan callback redraw (mis. untuk `AttachedShape` Cairo) agar otomatis ikut ganti warna.
pub fn on_change<F: Fn() + 'static>(f: F) {
    REDRAW_HOOKS.with(|hooks| hooks.borrow_mut().push(Box::new(f)));
}

/// Pasang `CssProvider` dan terapkan tema awal + mode ikon pilihan pengguna.
pub fn init(id: ThemeId, icon_mode: IconMode) {
    CURRENT.store(id.to_u8(), Ordering::Relaxed);
    CURRENT_ICON_MODE.store(icon_mode_to_u8(icon_mode), Ordering::Relaxed);
    sync_gtk_settings(id, icon_mode);
    let provider = CssProvider::new();
    let css = full_css(id);
    provider.load_from_data(&css);

    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    PROVIDER.with(|p| *p.borrow_mut() = Some(provider));
}

/// Ganti tema secara langsung tanpa restart aplikasi.
pub fn apply(id: ThemeId) {
    CURRENT.store(id.to_u8(), Ordering::Relaxed);
    sync_umbriel_colors(&Palette::of(id));
    sync_gtk_settings(id, current_icon_mode());
    let css = full_css(id);
    PROVIDER.with(|p| {
        if let Some(provider) = p.borrow().as_ref() {
            provider.load_from_data(&css);
        }
    });
    REDRAW_HOOKS.with(|hooks| {
        for hook in hooks.borrow().iter() {
            hook();
        }
    });
}

/// Ganti mode ikon aplikasi (Default bawaan aplikasi vs Custom YAMIS) secara langsung.
/// Widget shell tetap memakai YAMIS agar tidak terjadi missing icon pada bar/popup.
pub fn apply_icon_mode(icon_mode: IconMode) {
    CURRENT_ICON_MODE.store(icon_mode_to_u8(icon_mode), Ordering::Relaxed);
    icons::set_app_default_mode(icon_mode == IconMode::AppDefault);
}

/// Stylesheet modular per komponen/widget yang digabung saat kompilasi ke 1 `CssProvider` global.
/// Urutan cascade dijaga: `base.css` (reset & fallback token) paling awal, disusul shell & widget,
/// lalu `motion/motion.css` + variabel tema `:root` paling akhir.
const MODULAR_CSS: &str = concat!(
    include_str!("base.css"),
    "\n",
    include_str!("bar.css"),
    "\n",
    include_str!("popup.css"),
    "\n",
    include_str!("dock.css"),
    "\n",
    include_str!("desktop.css"),
    "\n",
    include_str!("context_menu.css"),
    "\n",
    include_str!("widgets/workspaces.css"),
    "\n",
    include_str!("widgets/workspace_strip.css"),
    "\n",
    include_str!("widgets/layout_mode.css"),
    "\n",
    include_str!("widgets/clock.css"),
    "\n",
    "\n",
    include_str!("widgets/battery.css"),
    "\n",
    include_str!("widgets/network.css"),
    "\n",
    "
",
    "\n",
    include_str!("widgets/calendar.css"),
    "\n",
    include_str!("widgets/launcher.css"),
    "\n",
    include_str!("widgets/wallpaper_picker.css"),
    "\n",
    include_str!("widgets/control_center.css"),
    include_str!("widgets/lockscreen.css"),
    include_str!("widgets/desktop_widgets.css"),
    include_str!("widgets/music_popup.css"),
    "\n",
    include_str!("widgets/sidebar_overview.css"),
    "\n",
    include_str!("widgets/clipboard.css"),
    "\n",
    include_str!("widgets/cheatsheet.css"),
    "\n",
    include_str!("widgets/capture.css"),
    "\n",
    include_str!("widgets/osd.css"),
    "\n",
    include_str!("widgets/radial_menu.css"),
    "\n",
    include_str!("widgets/screen_draw.css"),
    "\n",
    include_str!("widgets/boot_greeting.css"),
    "\n",
    include_str!("widgets/recording_osd.css"),
    "
",
    include_str!("motion/motion.css"),
);

const SETTINGS_APP_CSS: &str = concat!(
    ".cc-scrim { background-color: rgba(10, 12, 18, 0.56); opacity: 0.0; transition: opacity 220ms cubic-bezier(0.16, 1, 0.3, 1); }\n",
    ".cc-scrim.open { opacity: 1.0; }\n",
    include_str!("widgets/settings/settings.css"),
    "\n",
    include_str!("motion/motion.css"),
);

static SETTINGS_APP_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FONT_SCALE_X100: AtomicU16 = AtomicU16::new(100);

/// Inisialisasi CSS khusus untuk aplikasi mandiri `dawnshell-settings` (hanya memuat
/// `settings.css` + `motion.css` + palet aktif, tanpa 20+ stylesheet widget bar/desktop).
pub fn init_settings_app(id: ThemeId, icon_mode: IconMode) {
    SETTINGS_APP_MODE.store(true, Ordering::Relaxed);
    init(id, icon_mode);
}

/// Skala font global shell (90-140%): semua `font-size: Xpx` di CSS modular
/// diskalakan saat stylesheet dimuat, jadi bar/popup/Control Center/Settings
/// ikut membesar tanpa mengubah display scale.
pub fn set_font_scale(scale: f32) {
    let x100 = (scale.clamp(0.8, 1.6) * 100.0).round() as u16;
    if FONT_SCALE_X100.swap(x100, Ordering::Relaxed) == x100 {
        return;
    }
    let css = full_css(current_id());
    PROVIDER.with(|p| {
        if let Some(provider) = p.borrow().as_ref() {
            provider.load_from_data(&css);
        }
    });
}

fn scale_font_sizes(css: &str, factor: f64) -> String {
    if (factor - 1.0).abs() < 0.001 {
        return css.to_string();
    }
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(idx) = rest.find("font-size:") {
        let (head, tail) = rest.split_at(idx + "font-size:".len());
        out.push_str(head);
        let tail = tail.trim_start_matches(' ');
        let num_len = tail
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(tail.len());
        let (num, after) = tail.split_at(num_len);
        if let Some(stripped) = after.strip_prefix("px") {
            if let Ok(v) = num.parse::<f64>() {
                out.push_str(&format!(" {:.1}px", v * factor));
                rest = stripped;
                continue;
            }
        }
        out.push(' ');
        out.push_str(num);
        rest = after;
    }
    out.push_str(rest);
    out
}

pub fn full_css(id: ThemeId) -> String {
    let factor = FONT_SCALE_X100.load(Ordering::Relaxed) as f64 / 100.0;
    let base = if SETTINGS_APP_MODE.load(Ordering::Relaxed) {
        SETTINGS_APP_CSS
    } else {
        MODULAR_CSS
    };
    let css = format!("{}\n{}", base, Palette::of(id).css_vars());
    scale_font_sizes(&css, factor)
}

pub fn settings_app_css(id: ThemeId) -> String {
    let factor = FONT_SCALE_X100.load(Ordering::Relaxed) as f64 / 100.0;
    let css = format!("{}\n{}", SETTINGS_APP_CSS, Palette::of(id).css_vars());
    scale_font_sizes(&css, factor)
}

const WIDGET_ICON_THEME: &str = "yet-another-monochrome-icon-set";

fn icon_theme_exists(name: &str) -> bool {
    let mut dirs = vec![
        std::path::PathBuf::from("/usr/share/icons"),
        std::path::PathBuf::from("/usr/local/share/icons"),
    ];
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            dirs.insert(0, std::path::PathBuf::from(xdg).join("icons"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        dirs.insert(
            0,
            std::path::PathBuf::from(&home).join(".local/share/icons"),
        );
        dirs.insert(0, std::path::PathBuf::from(&home).join(".icons"));
    }
    dirs.into_iter()
        .any(|d| d.join(name).join("index.theme").is_file())
}

fn resolve_widget_icon_theme() -> &'static str {
    for candidate in [WIDGET_ICON_THEME, "Papirus-Dark", "breeze-dark", "Adwaita"] {
        if icon_theme_exists(candidate) {
            return candidate;
        }
    }
    "Adwaita"
}

fn sync_gtk_settings(id: ThemeId, icon_mode: IconMode) {
    icons::set_app_default_mode(icon_mode == IconMode::AppDefault);
    if gtk::is_initialized() {
        if let Some(settings) = gtk::Settings::default() {
            // GTK 4.20+: gunakan `gtk-interface-color-scheme` agar bebas warning deprecated
            if let Some(prop) = settings.find_property("gtk-interface-color-scheme") {
                if let Some(enum_cls) = gtk::glib::EnumClass::with_type(prop.value_type()) {
                    // GtkInterfaceColorScheme: DARK = 2, LIGHT = 3
                    let raw = if id.is_dark() { 2 } else { 3 };
                    if let Some(val) = enum_cls.to_value(raw) {
                        settings.set_property_from_value("gtk-interface-color-scheme", &val);
                    }
                }
            } else {
                settings.set_gtk_application_prefer_dark_theme(id.is_dark());
            }
            settings.set_gtk_icon_theme_name(Some(resolve_widget_icon_theme()));
        }
    }
}

fn parse_hex_rgb(hex: &str) -> (f64, f64, f64) {
    let s = hex.trim_start_matches('#');
    if s.len() < 6 {
        return (0.14, 0.16, 0.20);
    }
    let byte = |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0) as f64 / 255.0;
    (byte(0), byte(2), byte(4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_rgb_parses_accurately() {
        let (r, g, b) = Palette::of(ThemeId::Nord).bg_rgb();
        assert!((r - 0x24 as f64 / 255.0).abs() < 0.001);
        assert!((g - 0x29 as f64 / 255.0).abs() < 0.001);
        assert!((b - 0x33 as f64 / 255.0).abs() < 0.001);
    }

    #[test]
    fn all_themes_generate_valid_root_vars() {
        for id in ThemeId::ALL {
            let css = full_css(id);
            assert!(css.contains(":root {"));
            assert!(css.contains("--bg:"));
            assert!(!css.contains("@define-color"));
        }
    }

    #[test]
    fn modular_css_includes_all_widgets_with_balanced_braces() {
        let css = full_css(ThemeId::Nord);
        assert_eq!(css.matches('{').count(), css.matches('}').count());
        for selector in [
            ".bar-container",
            ".popup-container",
            ".dock-container",
            ".desktop-root",
            "popover.ctx-menu",
            ".workspaces-track",
            ".layout-mode-btn",
            ".clock-btn",
            ".audio-btn",
            ".battery",
            ".net-btn",
            ".calendar-side",
            ".launcher-root",
            ".wallpick-scrim",
            ".cc-card",
            ".capture-window",
            ".osd-card",
            ".reduced-motion",
        ] {
            assert!(
                css.contains(selector),
                "CSS modular kehilangan selector {selector}"
            );
        }
        let sc = settings_app_css(ThemeId::Nord);
        assert_eq!(sc.matches('{').count(), sc.matches('}').count());
        assert!(sc.contains(".sp-settings-card"));
        assert!(sc.contains(".cc-scrim"));
    }
}
