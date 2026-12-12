use super::*;

/// 中文占比高就译成英文，否则译成中文；方向只影响 to，from 始终让百度自动检测。
pub fn translation_pair(text: &str) -> (&'static str, &'static str) {
    let total = text.chars().count().max(1);
    let cjk = text
        .chars()
        .filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
        .count();
    if cjk * 100 / total >= 15 {
        ("auto", "en")
    } else {
        ("auto", "zh")
    }
}

/// 通用翻译单次建议 6000 字节（约 2000 汉字），按 UTF-8 字节切块并限制总块数。
pub fn translation_chunks(text: &str, byte_limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if !current.is_empty() && current.len() + ch.len_utf8() > byte_limit {
            if out.len() >= 7 {
                break;
            }
            out.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// 翻译在后台线程做；结果统一回投 UiEvent，UI 线程只负责显示。
pub fn spawn_translation(
    tx: mpsc::Sender<UiEvent>,
    cfg: TranslateConfig,
    key: String,
    text: String,
) {
    let (from, to) = translation_pair(&text);
    std::thread::spawn(move || {
        let result = translation_chunks(&text, 5000)
            .into_iter()
            .map(|part| astrabar::core::translate::translate(&part, from, to, &cfg))
            .collect::<Result<Vec<_>, String>>()
            .map(|parts| parts.join("\n"));
        let _ = tx.send(UiEvent::Translate(key, result));
    });
}

pub fn flash_notice(notice: &mut String, until: &mut Instant, text: &str) {
    *notice = text.to_string();
    *until = Instant::now() + std::time::Duration::from_secs(3);
}
