//! Text-to-speech rules for the platforms beyond macOS (#170, DESIGN
//! v2.36): the rate scale and the voice for a reply's language. Pure, so
//! they are tested on every OS.

use super::Voice;
use crate::speech::voice_language;

/// The `ttsRate` setting (AVSpeechUtterance's 0 to 1, 0.5 normal) on
/// SAPI's -10 to 10 scale (0 normal), linearly.
pub fn sapi_rate(rate: f64) -> i32 {
    if !rate.is_finite() {
        return 0;
    }
    ((rate - 0.5) * 20.0).round().clamp(-10.0, 10.0) as i32
}

/// Common characters written differently in the two scripts, simplified
/// then traditional, pair by pair.
const SCRIPT_PAIRS: [(char, char); 40] = [
    ('这', '這'),
    ('个', '個'),
    ('们', '們'),
    ('说', '說'),
    ('来', '來'),
    ('对', '對'),
    ('时', '時'),
    ('会', '會'),
    ('为', '為'),
    ('与', '與'),
    ('过', '過'),
    ('还', '還'),
    ('开', '開'),
    ('问', '問'),
    ('题', '題'),
    ('无', '無'),
    ('请', '請'),
    ('点', '點'),
    ('后', '後'),
    ('应', '應'),
    ('发', '發'),
    ('现', '現'),
    ('经', '經'),
    ('机', '機'),
    ('关', '關'),
    ('体', '體'),
    ('里', '裡'),
    ('实', '實'),
    ('写', '寫'),
    ('让', '讓'),
    ('样', '樣'),
    ('试', '試'),
    ('码', '碼'),
    ('错', '錯'),
    ('误', '誤'),
    ('设', '設'),
    ('载', '載'),
    ('运', '運'),
    ('动', '動'),
    ('长', '長'),
];

/// Whether Chinese text is in traditional characters: more of the pairs'
/// traditional forms than simplified ones. An approximation of macOS's
/// NLLanguageRecognizer choice between the two, enough to pick a region's
/// voice; a tie is simplified.
pub fn is_traditional_chinese(text: &str) -> bool {
    let (mut simplified, mut traditional) = (0usize, 0usize);
    for character in text.chars() {
        for (simple, full) in SCRIPT_PAIRS {
            if character == simple {
                simplified += 1;
            } else if character == full {
                traditional += 1;
            }
        }
    }
    traditional > simplified
}

/// A language tag's primary subtag, lowercased: `zh-CN` is `zh`.
pub fn primary_subtag(tag: &str) -> String {
    tag.trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_lowercase()
}

/// The voice that speaks `text` (macOS: `TTSService.resolveVoice`): the
/// chosen one when it is installed and speaks the text's language (the
/// core's `voice_language`), else the first installed voice that does,
/// else `None` for the system default. For Chinese, a voice of the text's
/// script region (simplified: CN, SG; traditional: TW, HK, MO) wins.
pub fn pick_voice(
    voices: &[Voice],
    text: &str,
    language: Option<&str>,
    chosen: Option<&str>,
) -> Option<String> {
    let wanted = voice_language(text, language);
    let speaks = |voice: &&Voice| primary_subtag(&voice.language) == wanted;
    if let Some(chosen) = chosen {
        if let Some(voice) = voices
            .iter()
            .filter(speaks)
            .find(|voice| voice.id == chosen)
        {
            return Some(voice.id.clone());
        }
    }
    let matching: Vec<&Voice> = voices.iter().filter(speaks).collect();
    if wanted == "zh" {
        let traditional = is_traditional_chinese(text);
        let regions: &[&str] = if traditional {
            &["tw", "hk", "mo"]
        } else {
            &["cn", "sg"]
        };
        let regional = matching.iter().find(|voice| {
            let tag = voice.language.to_lowercase().replace('_', "-");
            regions
                .iter()
                .any(|region| tag.ends_with(&format!("-{region}")))
        });
        if let Some(voice) = regional {
            return Some(voice.id.clone());
        }
    }
    matching.first().map(|voice| voice.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(id: &str, language: &str) -> Voice {
        Voice {
            id: id.to_owned(),
            name: id.to_owned(),
            language: language.to_owned(),
        }
    }

    #[test]
    fn the_rate_scale_is_linear_around_normal() {
        assert_eq!(sapi_rate(0.5), 0);
        assert_eq!(sapi_rate(0.0), -10);
        assert_eq!(sapi_rate(1.0), 10);
        assert_eq!(sapi_rate(0.6), 2);
        assert_eq!(sapi_rate(5.0), 10);
        assert_eq!(sapi_rate(f64::NAN), 0);
    }

    #[test]
    fn the_voice_speaks_the_reply_s_language() {
        let voices = [
            voice("Microsoft Zira Desktop", "en-US"),
            voice("Microsoft Hanhan Desktop", "zh-TW"),
            voice("Microsoft Huihui Desktop", "zh-CN"),
        ];
        let english = "This reply is plainly written in English, long enough to tell.";
        let chinese = "这个回复是用简体中文写的，足够长，可以判断出它的语言。";
        assert_eq!(
            pick_voice(&voices, english, None, None).as_deref(),
            Some("Microsoft Zira Desktop")
        );
        assert_eq!(
            pick_voice(&voices, chinese, None, None).as_deref(),
            Some("Microsoft Huihui Desktop"),
            "simplified text, CN voice"
        );
        assert_eq!(
            pick_voice(&voices, chinese, None, Some("Microsoft Zira Desktop")).as_deref(),
            Some("Microsoft Huihui Desktop"),
            "a chosen voice of another language yields"
        );
        assert_eq!(
            pick_voice(&voices, english, Some("en"), Some("Microsoft Zira Desktop")).as_deref(),
            Some("Microsoft Zira Desktop")
        );
        assert_eq!(
            pick_voice(&voices[..1], chinese, None, None),
            None,
            "no Chinese voice: the system's default"
        );
        let traditional = "這個回覆是用繁體中文寫的，夠長了，可以判斷出它的語言。";
        assert!(is_traditional_chinese(traditional) && !is_traditional_chinese(chinese));
        assert_eq!(
            pick_voice(&voices, traditional, None, None).as_deref(),
            Some("Microsoft Hanhan Desktop")
        );
        assert_eq!(primary_subtag("zh_TW"), "zh");
    }
}
