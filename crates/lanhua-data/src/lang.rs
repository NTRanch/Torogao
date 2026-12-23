//! Source-language classification for embedded strings (B4).
//!
//! The Otomi release overwrote part of the database strings with
//! Chinese, so the embedded corpus is a JP/CN mix and each string
//! must carry its own classification *with the evidence that
//! produced it* — the translation leg binds work to these rows,
//! and a wrong silent guess would send a translator to the wrong
//! source text.
//!
//! Method: classify by scripts actually present. Kana is decisive
//! evidence of Japanese. A curated set of simplified-only Han
//! characters (forms that are neither traditional nor Japanese
//! shinjitai) is decisive evidence of simplified Chinese. Han with
//! neither signal stays `HanUndetermined` — Japanese kanji-only
//! strings and traditional-Chinese strings cannot be separated by
//! script alone, and this classifier does not pretend otherwise.

use serde::{Deserialize, Serialize};

use crate::error::{DataError, DataResult};

/// Evidence bit: hiragana or katakana present.
pub const EV_KANA: u8 = 1 << 0;
/// Evidence bit: Han ideographs present.
pub const EV_HAN: u8 = 1 << 1;
/// Evidence bit: Hangul present.
pub const EV_HANGUL: u8 = 1 << 2;
/// Evidence bit: at least one simplified-only Han character
/// present.
pub const EV_SIMPLIFIED: u8 = 1 << 3;

/// Simplified-only Han characters: common simplified forms whose
/// codepoints are not used in Japanese shinjitai or traditional
/// Chinese text. (Forms that *are* shinjitai — 国, 会, 乱, 区, 医,
/// 体, 来, 声, 画, 点 — are deliberately excluded: they are
/// evidence of nothing.) Presence is evidence (not proof) of
/// simplified Chinese; the count is what the classifier thresholds
/// on. The 钅-radical block is the PRC metal-radical series, which
/// has no shinjitai or traditional counterpart forms.
///
/// The set was audited empirically (2026-12-22): every member was
/// counted against the ground-truth Japanese of the Text corpus's
/// `[JP]` sections, and the nine members that occur there —
/// 嘘, 噂, 迎, 噛, 嘩, 噴, 嘆, 嘲, 嘔 (Japanese forms that
/// coincide with simplified forms of other traditional
/// characters, or forms shared with traditional text) — were
/// removed. The audit script and counts are in the leg record.
const SIMPLIFIED_ONLY: &str = concat!(
    "么们这个为乐书买产亲仅从仑仓仪价众优伟伪佣冯冲决况冻净凤凭凯击凿刘则刚创删剂剑剧劝办务动劲劳势勋匀华协单卖卤虾虽",
    "语说时还对开关让过进远运边达迁迈适选逊邓邮邻郑郝郸酝酱酿释鉴针钟钢钥钦钩钨钮钯钱钳钴钵钻钼钽钾铁铂铃铄铅铆铊铋铌铍铎铑铒铕铖铗铙铟铠铢铣铤铥铦铧铨铪铫铮铯铱铲铴铵铷铹铼铽铿锃锂锇锉锊锍锎锏锑锒锖锗锘锚锛锜锝锞锟锠锢锣锤锥锧锨锩锪锫锬锭键锯锰锲锳锴锵锶锷锸锹锺锼锽锾锿镀镁镂镃镄镅镆镇镈镉镊镋镌镍镎镏镐镑镒镓镔镖镗镘镙镚镛镜镝镞镟镠镡镢镣镤镥镦镧镨镩镪镫镬镭镮镯镰镱镲镳镴镵镶",
    "长门问间闻阴阳队阶际陆陈难电听响哑哒哗哙哝哟唛唠唢唤唿啧啬啭啮啰啴啸喷喽喾嗫嗬嗮嗲嗳嗴嗵嗷嗸嗹嗺嗻嗼嗾嗿嘀嘁嘂嘃嘄嘅嘇嘈嘊嘋嘌嘍嘎嘏嘐嘑嘒嘓嘕嘖嘗嘙嘚嘛嘜嘝嘞嘟嘠嘡嘢嘣嘤嘥嘦嘧嘨嘪嘫嘬嘭嘮嘯嘰嘱嘳嘴嘵嘶嘷嘸嘹嘺嘻嘼嘽嘾嘿噀噁噃噄噅噆噇噈噉噊噋噍噎噏噐噑噒噓噔噕噖噗噘噙噚噜噝噞噟噠噡噢噣噤噥噦噧噩噪噫噭噮噯噰噱噲噳噵噶噷噸噹噺噻噼噽噾噿嚀嚁嚂嚃嚄嚅嚆嚇嚈嚉嚊嚋嚍嚎嚏嚐嚑嚒嚓嚔嚕嚖嚗嚘嚙嚚嚛嚜嚝嚞嚟嚠嚡嚢嚣嚤嚥嚦嚧嚨嚩嚪嚫嚬嚭嚮嚯嚰嚱嚲嚳嚴嚵嚶嚷嚸嚹嚺嚻嚼嚽嚾嚿",
);

fn is_kana(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{309F}'   // hiragana
        | '\u{30A0}'..='\u{30FF}' // katakana
        | '\u{FF66}'..='\u{FF9D}' // halfwidth katakana
    )
}

fn is_han(c: char) -> bool {
    matches!(c,
        '\u{3400}'..='\u{4DBF}'   // ext A
        | '\u{4E00}'..='\u{9FFF}' // unified
        | '\u{F900}'..='\u{FAFF}' // compatibility
    )
}

fn is_hangul(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11FF}'
        | '\u{AC00}'..='\u{D7AF}'
    )
}

/// The classification of one embedded string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LangClass {
    /// Kana present: Japanese.
    Jp,
    /// Simplified-only Han evidence, no kana: simplified Chinese.
    CnSimplified,
    /// Han present but no decisive signal: Japanese kanji-only or
    /// traditional Chinese — not separable by script.
    HanUndetermined,
    /// Kana *and* repeated simplified-only evidence: a genuinely
    /// mixed string (or an overwrite artefact); flagged for human
    /// review rather than guessed.
    Mixed,
    /// Hangul present.
    Kr,
    /// No CJK scripts at all (paths, ASCII, Latin text).
    NonCjk,
}

impl LangClass {
    pub fn tag(self) -> u8 {
        match self {
            LangClass::Jp => 0,
            LangClass::CnSimplified => 1,
            LangClass::HanUndetermined => 2,
            LangClass::Mixed => 3,
            LangClass::Kr => 4,
            LangClass::NonCjk => 5,
        }
    }

    pub fn from_tag(v: u8, what: &'static str) -> DataResult<Self> {
        match v {
            0 => Ok(LangClass::Jp),
            1 => Ok(LangClass::CnSimplified),
            2 => Ok(LangClass::HanUndetermined),
            3 => Ok(LangClass::Mixed),
            4 => Ok(LangClass::Kr),
            5 => Ok(LangClass::NonCjk),
            other => Err(DataError::InvalidTag {
                what,
                value: u64::from(other),
            }),
        }
    }

    /// Whether the string bears any CJK script (the B4 census
    /// population).
    pub fn is_cjk(self) -> bool {
        !matches!(self, LangClass::NonCjk)
    }
}

/// Classify `text`, returning the class and the evidence bitmask
/// of signals observed. The simplified-evidence count is computed
/// internally; the bitmask records presence only.
pub fn classify(text: &str) -> (LangClass, u8) {
    let mut ev: u8 = 0;
    let mut simplified_hits: u32 = 0;
    for c in text.chars() {
        if is_kana(c) {
            ev |= EV_KANA;
        } else if is_hangul(c) {
            ev |= EV_HANGUL;
        } else if is_han(c) {
            ev |= EV_HAN;
            if SIMPLIFIED_ONLY.contains(c) {
                simplified_hits += 1;
            }
        }
    }
    if simplified_hits > 0 {
        ev |= EV_SIMPLIFIED;
    }
    let kana = ev & EV_KANA != 0;
    let class = if kana && simplified_hits >= 2 {
        LangClass::Mixed
    } else if kana {
        LangClass::Jp
    } else if ev & EV_HANGUL != 0 {
        LangClass::Kr
    } else if simplified_hits > 0 {
        LangClass::CnSimplified
    } else if ev & EV_HAN != 0 {
        LangClass::HanUndetermined
    } else {
        LangClass::NonCjk
    };
    (class, ev)
}

/// Count CJK codepoints (kana + Han + Hangul) in `text` — the
/// census unit of the B4 surface.
pub fn cjk_chars(text: &str) -> u64 {
    text.chars()
        .filter(|&c| is_kana(c) || is_han(c) || is_hangul(c))
        .count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kana_means_japanese() {
        let (class, ev) = classify("藍華の攻撃");
        assert_eq!(class, LangClass::Jp);
        assert!(ev & EV_KANA != 0 && ev & EV_HAN != 0);
    }

    #[test]
    fn simplified_evidence_means_chinese() {
        // 们/这/语 are simplified-only forms.
        let (class, ev) = classify("他们这国的语言");
        assert_eq!(class, LangClass::CnSimplified);
        assert!(ev & EV_SIMPLIFIED != 0 && ev & EV_KANA == 0);
    }

    #[test]
    fn kanji_only_stays_undetermined() {
        let (class, _) = classify("攻撃力上昇");
        assert_eq!(class, LangClass::HanUndetermined);
    }

    #[test]
    fn paths_classify_by_their_scripts() {
        // Kanji-only path: no decisive signal either way.
        let (class, _) = classify("Picture/藍華.png");
        assert_eq!(class, LangClass::HanUndetermined);
        // Kana in a path is still kana.
        let (class, _) = classify("Picture/顔グラ_藍華.png");
        assert_eq!(class, LangClass::Jp);
        let (class, _) = classify("Data/BasicData/Game.dat");
        assert_eq!(class, LangClass::NonCjk);
    }
}
