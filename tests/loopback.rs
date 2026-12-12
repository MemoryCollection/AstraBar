//! 真实端口端到端：start_server + post_watch，验证 watch 进程投递的消息能到达主程序回调。
//! 因为端口全局唯一，此测试串行且用 Once 起一次 server。

use std::sync::mpsc;
use std::time::Duration;

use astrabar::mail_ipc::{post_watch, start_server, NoticePayload, WatchMessage};

#[test]
fn watch_notice_reaches_server() {
    let (tx, rx) = mpsc::channel();
    let stop = match start_server(move |env| {
        let _ = tx.send(env);
    }) {
        Ok(s) => s,
        Err(e) => panic!("server 启动失败（端口可能被占用）: {e}"),
    };

    std::thread::sleep(Duration::from_millis(100));
    let ok = post_watch(WatchMessage::Notice(NoticePayload {
        id: "e2e:1".into(),
        title: "123456".into(),
        line: "测试邮件".into(),
        footer: "点击打开".into(),
        account_id: "acct".into(),
        uid: 1,
        accent: 0xFF_FFC857,
    }));
    assert!(ok, "post_watch 投递失败");

    let env = rx.recv_timeout(Duration::from_secs(3)).expect("server 没收到消息");
    match env {
        astrabar::mail_ipc::Envelope::Watch(WatchMessage::Notice(n)) => {
            assert_eq!(n.id, "e2e:1");
            assert_eq!(n.title, "123456");
        }
        _ => panic!("错误的消息类型"),
    }
    stop.stop();
}
