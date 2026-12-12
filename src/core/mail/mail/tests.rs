use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub fn extracts_six_digit_code_near_keyword() {
        let body = "您好，\n我们收到一个登录请求。请使用下面的验证码完成登录：\n482913\n如果这不是你本人操作，可以忽略。";
        assert_eq!(extract_code(body).as_deref(), Some("482913"));
    }

    #[test]
    pub fn ignores_long_numbers_without_code_keyword() {
        assert_eq!(extract_code("订单号 20261206000123，金额 128.00 元"), None);
    }

    #[test]
    pub fn prefers_six_digit_over_year() {
        let body = "2026 年 12 月，您的验证码是 829130，有效期 10 分钟。";
        assert_eq!(extract_code(body).as_deref(), Some("829130"));
    }

    #[test]
    pub fn extracts_validity_and_category() {
        assert_eq!(extract_validity("验证码 482913，10 分钟内有效"), "10 分钟内有效");
        assert_eq!(category_for("您的登录验证码", "noreply@github.com"), "验证码");
        assert_eq!(category_for("新歌上线", "music@163.com"), "订阅");
    }

    /// GBK 编码的中文邮件：主题/发件人采用 RFC2047，正文采用 base64 + GBK。
    /// mail-parser 必须启用 full_encoding，否则这里会解成 UTF-8 乱码且抽不到验证码。
    #[test]
    pub fn parses_gbk_encoded_words_and_body() {
        let raw = concat!(
            "From: =?GBK?B?x+XH7w==?= <csszue@126.com>\r\n",
            "Subject: =?GBK?B?08q8/rLiytQ=?=\r\n",
            "Date: Fri, 11 Dec 2026 17:41:19 +0800\r\n",
            "MIME-Version: 1.0\r\n",
            "Content-Type: text/plain; charset=\"GBK\"\r\n",
            "Content-Transfer-Encoding: base64\r\n",
            "\r\n",
            "0enWpMLro7oxMjMxMjMNCg0K",
        );
        let mail = parse_message(raw.as_bytes(), &MailAccount::default(), 1, true);
        assert_eq!(mail.subject, "邮件测试");
        assert_eq!(mail.from_name, "清秋");
        assert!(mail.body.contains("验证码：123123"), "正文应正确解码: {:?}", mail.body);
        assert_eq!(mail.code.as_deref(), Some("123123"));
    }

    /// 本地假 IMAP 服务器：验证 imap_ssl=false 时走 STARTTLS 协商（先明文问候、再发 STARTTLS），
    /// 而不是误走 SSL 直接握手。服务器拒绝升级，断言错误落在 STARTTLS 阶段。
    #[test]
    pub fn non_ssl_account_negotiates_starttls_before_login() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
            stream.write_all(b"* OK fake IMAP ready\r\n").unwrap();
            let mut buf = [0u8; 256];
            let n = stream.read(&mut buf).unwrap_or(0);
            let command = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(command.to_uppercase().contains("STARTTLS"), "应先协商 STARTTLS: {command:?}");
            // imap crate 会校验响应 tag 与命令一致，回显客户端实际 tag。
            let tag = command.split_whitespace().next().unwrap_or("a1");
            stream.write_all(format!("{tag} NO STARTTLS unavailable\r\n").as_bytes()).ok();
            command
        });

        let mut account = MailAccount::default();
        account.imap_host = "127.0.0.1".into();
        account.imap_port = port;
        account.imap_ssl = false;
        let err = connect(&account).err().expect("假服务器拒绝升级应失败");
        assert!(err.contains("STARTTLS"), "错误应来自 STARTTLS 阶段: {err}");
        server.join().unwrap();
    }

    #[test]
    pub fn provider_presets_cover_major_mailboxes() {
        let mut a = MailAccount::default();
        apply_provider(&mut a, "qq");
        assert_eq!(a.imap_host, "imap.qq.com");
        assert_eq!(a.imap_port, 993);
        assert!(a.imap_ssl);
        apply_provider(&mut a, "custom");
        assert!(a.imap_host.is_empty());
        assert_eq!(provider_for("unknown").key, "custom");
    }

    /// 真机连通性探针：设 `ASTRABAR_MAIL_LIVE=1` 才跑，结果写 target/mail-live.txt。
    /// 从 data/mail-accounts.json 读取账号数组（UI 层负责落盘），不打印授权码。
    #[test]
    pub fn live_accounts_when_enabled() {
        if std::env::var_os("ASTRABAR_MAIL_LIVE").is_none() {
            return;
        }
        let deployed = crate::core::support::data_path("mail-accounts.json");
        let path = if deployed.exists() {
            deployed
        } else {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/mail-accounts.json")
        };
        let text = std::fs::read_to_string(&path).expect("读取邮箱账号配置失败");
        let accounts: Vec<MailAccount> = serde_json::from_str(&text).expect("解析邮箱账号配置失败");
        let mut lines = Vec::new();
        for account in accounts.iter().filter(|a| a.enabled) {
            let result = test_account(account);
            lines.push(format!(
                "{} {}:{} -> {}",
                account.display_name(),
                account.imap_host,
                account.imap_port,
                result.unwrap_or_else(|e| format!("失败: {e}"))
            ));
        }
        let _ = std::fs::write("target/mail-live.txt", lines.join("\n"));
    }

    #[test]
    pub fn snapshot_replaces_only_same_account_messages() {
        let mut a = MailAccount::default();
        a.id = "a".into();
        let mut b = MailAccount::default();
        b.id = "b".into();
        let mut snap = MailSnapshot::default();
        snap.replace_messages("a", vec![MailMessage {
            account_id: "a".into(), account_label: "A".into(), uid: 1,
            from_name: "x".into(), from_addr: "x@y".into(), subject: "s".into(),
            preview: "p".into(), body: "b".into(), date: "00:00".into(),
            code: None, validity: String::new(), label: "收件箱".into(), unread: true,
        }]);
        snap.replace_messages("b", Vec::new());
        assert_eq!(snap.messages.len(), 1);
        assert_eq!(snap.unread(None), 1);
        assert_eq!(snap.unread(Some("b")), 0);
    }

    #[test]
    pub fn css_lines_are_not_shown_as_body() {
        let raw = "\
Vercel
/* Scoped to importable projects detected: shared layout is unchanged. */
.webkit-text-fill-color:#ffffff !important;
@media (max-width: 600px) {
你的验证码是 123456。
";
        let cleaned = strip_css_lines(raw);
        assert!(cleaned.contains("Vercel"));
        assert!(cleaned.contains("你的验证码是 123456。"));
        assert!(!cleaned.contains("!important"));
        assert!(!cleaned.contains("Scoped to importable"));
        assert!(!cleaned.contains("@media"));
    }

    #[test]
    pub fn pending_read_survives_refetch() {
        let make = || MailMessage {
            account_id: "a".into(), account_label: "A".into(), uid: 7,
            from_name: "x".into(), from_addr: "x@y".into(), subject: "s".into(),
            preview: "p".into(), body: "b".into(), date: "00:00".into(),
            code: None, validity: String::new(), label: "收件箱".into(), unread: true,
        };
        let mut snap = MailSnapshot::default();
        snap.pending_read.push(("a".into(), 7));
        snap.replace_messages("a", vec![make()]);
        assert_eq!(snap.unread(None), 0, "服务端确认前重新拉取不能把已读改回去");

        let mut fresh = MailSnapshot::default();
        fresh.replace_messages("a", vec![make()]);
        assert_eq!(fresh.unread(None), 1);
    }

    #[test]
    pub fn pending_unread_survives_refetch() {
        let make = || MailMessage {
            account_id: "a".into(), account_label: "A".into(), uid: 9,
            from_name: "x".into(), from_addr: "x@y".into(), subject: "s".into(),
            preview: "p".into(), body: "b".into(), date: "00:00".into(),
            code: None, validity: String::new(), label: "收件箱".into(), unread: false,
        };
        let snap = Arc::new(Mutex::new(MailSnapshot::default()));
        let queue: MailUnreadQueue = Arc::new(Mutex::new(Vec::new()));
        snap.lock().unwrap().replace_messages("a", vec![make()]);
        mark_unread_locally(&snap, &queue, "a", 9);
        assert_eq!(snap.lock().unwrap().unread(None), 1);

        snap.lock().unwrap().replace_messages("a", vec![make()]);
        assert_eq!(snap.lock().unwrap().unread(None), 1);
        assert_eq!(queue.lock().unwrap().len(), 1);
    }

    /// 已读/未读按钮走 UID STORE，不能误发普通 STORE（会把序号当 UID）。
    #[test]
    pub fn set_seen_writes_uid_store_command() {
        use std::io::{Read, Write};
        use std::net::{TcpListener, TcpStream};

        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
            stream.write_all(b"* OK fake IMAP ready\r\n").unwrap();
            let mut buf = [0u8; 512];
            let n = stream.read(&mut buf).unwrap_or(0);
            let login = String::from_utf8_lossy(&buf[..n]).to_string();
            let login_tag = login.split_whitespace().next().unwrap_or("a1");
            stream.write_all(format!("{login_tag} OK LOGIN completed\r\n").as_bytes()).ok();
            let n = stream.read(&mut buf).unwrap_or(0);
            let store = String::from_utf8_lossy(&buf[..n]).to_string();
            let store_tag = store.split_whitespace().next().unwrap_or("a2");
            stream.write_all(format!("{store_tag} OK STORE completed\r\n").as_bytes()).ok();
            store
        });

        let mut client = imap::Client::new(TcpStream::connect(("127.0.0.1", port)).unwrap());
        client.read_greeting().unwrap();
        let mut session = client.login("user", "pass").unwrap();
        assert!(set_seen(&mut session, 42, true).is_ok());
        let store = server.join().unwrap();
        assert!(
            store.to_uppercase().contains("UID STORE 42 +FLAGS (\\SEEN)"),
            "应发 UID STORE +FLAGS: {store:?}"
        );
    }
}
