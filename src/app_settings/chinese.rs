//! Persisted Chinese dictation output preferences: character script
//! (`simplified`, `traditional_tw`, `traditional_hk`) and automatic spacing
//! between Chinese characters and Latin/number tokens (`cjk_spacing`).

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

static CHINESE_SCRIPT: AtomicU8 = AtomicU8::new(ChineseScript::Simplified as u8);
static CJK_SPACING: AtomicBool = AtomicBool::new(true);

pub(super) const fn default_cjk_spacing() -> bool {
    true
}

/// Which Chinese character standard Chinese dictation writes.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ChineseScript {
    #[default]
    Simplified = 0,
    TraditionalTw = 1,
    TraditionalHk = 2,
}

impl ChineseScript {
    pub const ALL: [Self; 3] = [Self::Simplified, Self::TraditionalTw, Self::TraditionalHk];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Simplified => "Simplified",
            Self::TraditionalTw => "Traditional (Taiwan)",
            Self::TraditionalHk => "Traditional (Hong Kong)",
        }
    }

    pub const fn from_index(index: usize) -> Self {
        match index {
            1 => Self::TraditionalTw,
            2 => Self::TraditionalHk,
            _ => Self::Simplified,
        }
    }

    const fn decode(raw: u8) -> Self {
        match raw {
            1 => Self::TraditionalTw,
            2 => Self::TraditionalHk,
            _ => Self::Simplified,
        }
    }
}

pub(crate) fn apply_chinese_output(script: ChineseScript, spacing: bool) {
    CHINESE_SCRIPT.store(script as u8, Ordering::Release);
    CJK_SPACING.store(spacing, Ordering::Release);
}

pub fn chinese_script() -> ChineseScript {
    ChineseScript::decode(CHINESE_SCRIPT.load(Ordering::Acquire))
}

pub fn cjk_spacing() -> bool {
    CJK_SPACING.load(Ordering::Acquire)
}
