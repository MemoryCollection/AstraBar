use super::*;

/// 从正文/主题里抽取验证码：优先 6 位数字，并要求附近有验证码语义词。
///
/// 只做本地文本评分，不联网、不写日志；避免把订单号/时间戳误判为验证码。
pub fn extract_code(text: &str) -> Option<String> {
    let lower: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let keywords = [
        "验证码", "校验码", "动态码", "一次性密码", "登录码", "安全码",
        "verification code", "verify code", "one-time", "passcode", "otp", "code",
    ];
    let mut best: Option<(i32, String)> = None;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        let len = i - start;
        if !(4..=8).contains(&len) {
            continue;
        }
        let digits: String = chars[start..i].iter().collect();
        // 以「字符」而非字节取窗口，中文关键词不会被切在 UTF-8 中间。
        let lo = start.saturating_sub(28);
        let hi = (i + 28).min(lower.len());
        let window: String = lower[lo..hi].iter().collect();
        if !keywords.iter().any(|k| window.contains(k)) {
            continue;
        }
        let mut score = match len {
            6 => 10,
            4 | 8 => 4,
            _ => 6,
        };
        if window.contains("验证码") || window.contains("校验码") || window.contains("verification code") {
            score += 5;
        }
        // 年份/日期形态降权，避免 20261206 被当成码。
        if len == 8 && (digits.starts_with("19") || digits.starts_with("20")) {
            score -= 4;
        }
        if best.as_ref().map_or(true, |(s, _)| score > *s) {
            best = Some((score, digits));
        }
    }
    best.map(|(_, digits)| digits)
}

/// 抽取有效期文案，例如「10 分钟内有效」。
pub fn extract_validity(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let n: String = chars[start..i].iter().collect();
            // 必须紧跟时间单位（允许空格）；验证码后面隔了逗号的不算，避免误把验证码当有效期。
            let after: String = chars[i..].iter().take(12).collect::<String>().to_ascii_lowercase();
            let trimmed = after.trim_start();
            if trimmed.starts_with("分钟") || trimmed.starts_with("minute") {
                return format!("{n} 分钟内有效");
            }
            if trimmed.starts_with("小时") || trimmed.starts_with("hour") {
                return format!("{n} 小时内有效");
            }
        } else {
            i += 1;
        }
    }
    String::new()
}

/// 列表标签：验证码 / 开发 / 订阅 / 收件箱。
pub fn category_for(subject: &str, from_addr: &str) -> &'static str {
    let s = format!("{subject} {from_addr}").to_ascii_lowercase();
    if s.contains("验证码") || s.contains("校验码") || s.contains("code") || s.contains("otp") {
        "验证码"
    } else if s.contains("github") || s.contains("gitlab") || s.contains("developer") {
        "开发"
    } else if s.contains("music") || s.contains("netease") || s.contains("163.com") || s.contains("newsletter") {
        "订阅"
    } else {
        "收件箱"
    }
}

/// Vercel 等通知邮件会把 CSS 直接塞进 text/plain；这些不是给读者看的正文。
/// 只删明显的样式行（!important、CSS 选择器、注释、媒体查询），保留正常冒号文本。
pub fn strip_css_lines(text: &str) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let is_selector = (t.starts_with('.') || t.starts_with('#') || t.starts_with('*'))
            && (t.contains(':') || t.contains('{'));
        let is_css = t.starts_with("/*")
            || t.starts_with('@')
            || t.contains("!important")
            || t.ends_with('}')
            || is_selector;
        if !is_css {
            out.push(line);
        }
    }
    out.join("\n")
}

/// 极简 HTML → 文本：<br>/</p> 换行，去掉标签与常见实体。
pub fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = html.chars().collect();
    let mut i = 0;
    let mut tag = String::new();
    // <style>/<script> 里的内容不是给用户看的正文；Vercel 一类通知邮件会塞满 CSS，
    // 不跳过的话面板里只剩大段 "color: #fff !important"。
    let mut skip_tag: Option<&'static str> = None;
    while i < chars.len() {
        match chars[i] {
            '<' => {
                tag.clear();
                i += 1;
                while i < chars.len() && chars[i] != '>' {
                    tag.push(chars[i]);
                    i += 1;
                }
                i += 1;
                let t = tag.trim().to_ascii_lowercase();
                if t.starts_with("style") {
                    skip_tag = Some("style");
                } else if t.starts_with("script") {
                    skip_tag = Some("script");
                } else if t.starts_with("/style") || t.starts_with("/script") {
                    skip_tag = None;
                } else if skip_tag.is_none()
                    && (t.starts_with("br") || t.starts_with("p ") || t == "p"
                        || t.starts_with("/p") || t.starts_with("div") || t.starts_with("/div")
                        || t.starts_with("tr"))
                {
                    out.push('\n');
                }
            }
            '&' if skip_tag.is_none() => {
                let rest: String = chars[i..(i + 10).min(chars.len())].iter().collect();
                if rest.starts_with("&nbsp;") {
                    out.push(' ');
                    i += 6;
                } else if rest.starts_with("&amp;") {
                    out.push('&');
                    i += 5;
                } else if rest.starts_with("&lt;") {
                    out.push('<');
                    i += 4;
                } else if rest.starts_with("&gt;") {
                    out.push('>');
                    i += 4;
                } else {
                    out.push('&');
                    i += 1;
                }
            }
            c if skip_tag.is_none() => {
                out.push(c);
                i += 1;
            }
            _ => {
                // <style>/<script> 内容：吞掉但不输出。
                i += 1;
            }
        }
    }
    normalize_ws(&out)
}

/// 折叠空白，保留段落换行。
pub fn normalize_ws(text: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if ch == '\n' {
                while out.ends_with(' ') { out.pop(); }
                if !out.ends_with('\n') { out.push('\n'); }
            } else {
                pending_space = !out.ends_with('\n');
            }
        } else {
            if pending_space && !out.is_empty() && !out.ends_with('\n') {
                out.push(' ');
            }
            pending_space = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

/// 把 RFC3339 时间转成面板用的「HH:MM / 昨天 / M月D日」。
pub fn display_date(rfc3339: &str) -> String {
    if rfc3339.len() < 16 {
        return String::new();
    }
    let day = &rfc3339[..10];
    let time = &rfc3339[11..16];
    unsafe {
        let st: SYSTEMTIME = GetLocalTime();
        let today = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
        if day == today {
            return time.to_string();
        }
        let yesterday = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay.saturating_sub(1).max(1));
        if day == yesterday {
            return "昨天".into();
        }
    }
    let month = day.get(5..7).unwrap_or("01").trim_start_matches('0');
    let md = day.get(8..10).unwrap_or("01").trim_start_matches('0');
    format!("{month}月{md}日")
}

/// 解析一封邮件的 RFC822 原文。
pub fn parse_message(raw: &[u8], account: &MailAccount, uid: u32, unread: bool) -> MailMessage {
    let parsed = MessageParser::new().parse(raw);
    let (subject, from_name, from_addr, date, body) = match parsed {
        Some(msg) => {
            let subject = msg.subject().unwrap_or("(无主题)").to_string();
            let mb = msg.from().and_then(|f| f.first());
            let from_name = mb.and_then(|m| m.name()).unwrap_or("").to_string();
            let from_addr = mb.and_then(|m| m.address()).unwrap_or("").to_string();
            let date = msg.date().map(|d| d.to_rfc3339()).unwrap_or_default();
            let mut body = msg.text_bodies().map(|s| s.into_owned()).collect::<Vec<_>>().join("\n");
            if body.trim().is_empty() {
                body = msg.html_bodies().map(|s| html_to_text(&s)).collect::<Vec<_>>().join("\n");
            } else if body.contains("</") {
                // 有些服务商把 HTML 塞在 text/plain 里；先去标签再展示，避免满屏 CSS。
                body = html_to_text(&body);
            }
            (subject, from_name, from_addr, date, normalize_ws(&strip_css_lines(&body)))
        }
        None => (
            "(无法解析的邮件)".into(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ),
    };
    let code = extract_code(&format!("{subject}\n{body}"));
    let label = if code.is_some() { "验证码" } else { category_for(&subject, &from_addr) }.to_string();
    let preview = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(3)
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(90)
        .collect();
    MailMessage {
        account_id: account.id.clone(),
        account_label: account.display_name(),
        uid,
        from_name,
        from_addr: from_addr.clone(),
        subject,
        preview,
        code,
        validity: extract_validity(&body),
        label,
        date: display_date(&date),
        body,
        unread,
    }
}
