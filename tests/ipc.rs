//! IPC 端到端：起 server，post 消息，验证回调收到。
//! 用独立端口避免与主程序冲突——这里直接测协议层的 to_line/from_line + TCP 回环。

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use astrabar::mail_ipc::{
    base64url_decode, base64url_encode, open_arguments, AppMessage, Envelope, NoticePayload,
    WatchMessage,
};

#[test]
fn notice_payload_survives_wire() {
    let p = NoticePayload {
        id: "acct:42".into(),
        title: "836214".into(),
        line: "发件人 · 主题".into(),
        footer: "点击打开邮箱".into(),
        account_id: "acct".into(),
        uid: 42,
        accent: 0xFF_FFC857,
    };
    let env = Envelope::Watch(WatchMessage::Notice(p.clone()));
    let line = env.to_line();
    let back = Envelope::from_line(&line).unwrap();
    match back {
        Envelope::Watch(WatchMessage::Notice(got)) => {
            assert_eq!(got.id, p.id);
            assert_eq!(got.title, "836214");
            assert_eq!(got.uid, 42);
            assert_eq!(got.accent, p.accent);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn app_clipboard_suppress_survives_wire() {
    let env = Envelope::App(AppMessage::ClipboardSuppress);
    let back = Envelope::from_line(&env.to_line()).unwrap();
    assert!(matches!(back, Envelope::App(AppMessage::ClipboardSuppress)));
}

#[test]
fn open_arguments_roundtrip() {
    let args = open_arguments("mail-中文-id", 12345);
    assert_eq!(args[0], "--open");
    assert_eq!(args[2], "12345");
    let id = base64url_decode(&args[1]).unwrap();
    assert_eq!(String::from_utf8(id).unwrap(), "mail-中文-id");
}

/// 验证 loopback TCP 上真实传输一行 JSON（模拟 client→server）。
#[test]
fn tcp_line_roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let env = Envelope::Watch(WatchMessage::Ready { pid: 9999 });

    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        line
    });

    let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    client.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
    client.write_all(env.to_line().as_bytes()).unwrap();
    client.flush().unwrap();

    let line = handle.join().unwrap();
    let back = Envelope::from_line(&line).unwrap();
    assert!(matches!(back, Envelope::Watch(WatchMessage::Ready { pid: 9999 })));
    // base64url 也顺便确认无非法命令行字符
    assert!(!base64url_encode(b"a b\"c").contains(' '));
}
