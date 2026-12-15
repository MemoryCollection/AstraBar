//! 日历页：飞书 App 凭据、OAuth 授权、提醒提前量、连接测试。

use dioxus::prelude::*;

use astrabar::core::calendar::model::FEISHU_REDIRECT_URI;

use crate::actions;
use crate::components::{btn, field, hint, section, status, toggle};
use crate::state::SettingsState;

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let enabled = s.feishu.enabled;
    let app_id = s.feishu.app_id.clone();
    let app_secret = s.feishu.app_secret.clone();
    let remind = s.feishu.remind_minutes;
    let authorized = s.feishu.is_authorized();
    let token_tail = if authorized {
        // 令牌含非 ASCII 时按字节切尾会 panic，用 chars 安全取尾部。
        let t = &s.feishu.user_access_token;
        let tail: String = t.chars().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        format!("已授权（令牌 …{tail}）")
    } else {
        "未授权".into()
    };
    let msg = s.feishu_status.clone();
    let busy = s.feishu_authorizing;
    drop(s);

    rsx! {
        {section("飞书日历与任务", rsx! {
            {toggle("启用日历", "顶部胶囊日期点击可打开日历窗口；日程到点弹横幅提醒", enabled,
                move |_| {
                    let mut s = st.write();
                    s.feishu.enabled = !s.feishu.enabled;
                    let cfg = s.feishu.clone();
                    let _ = crate::config::save_feishu(&cfg);
                })}
            div { class: "grid2",
                {field("App ID", app_id, false, move |e| st.write().feishu.app_id = e.value())}
                {field("App Secret", app_secret, true, move |e| st.write().feishu.app_secret = e.value())}
            }
            div { class: "grid2",
                div { class: "field",
                    span { class: "label", "回调地址（固定，无需修改）" }
                    input { r#type: "text", readonly: true, value: "{FEISHU_REDIRECT_URI}" }
                }
                {field("提醒提前量（分钟）", remind.to_string(), false, move |e| {
                    let v = e.value().trim().parse::<i64>().unwrap_or(10);
                    st.write().feishu.remind_minutes = v;
                })}
            }
            {hint("需在飞书开放平台创建自建应用，开通「日历」「任务」只读权限，并把上面的固定回调地址加入重定向 URL 白名单。")}
            div { class: "row",
                span { class: "row-name", "{token_tail}" }
                {btn("保存配置", false, false, move |_| actions::feishu_save(st))}
            }
            div { class: "row",
                {btn("授权并获取令牌", false, false, move |_| actions::feishu_authorize(st))}
                {btn("测试连接", false, false, move |_| actions::feishu_test(st))}
                if busy {
                    span { class: "row-name", "等待授权回调中…" }
                }
            }
            {status(&msg)}
        })}
        {section("使用说明", rsx! {
            {hint("主程序启动时同步一次飞书日程和「我负责的」任务，运行中只读本地缓存，不做实时刷新。")}
            {hint("点击顶部胶囊的日期打开日历：左侧月历按日打点，右侧显示当天日程与待办，勾选可直接操作。")}
            {hint("凭据只保存在 data/feishu.json，不会写入代码或日志。")}
        })}
    }
}
