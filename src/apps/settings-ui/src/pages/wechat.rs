//! 微信页：登录态快照的路径、备份、切换与快捷方式。

use dioxus::prelude::*;

use crate::actions;
use crate::components::{btn, field, hint, section, status};
use crate::state::{SettingsState, WeChatRow};

pub fn view() -> Element {
    let mut st = use_context::<Signal<SettingsState>>();
    let s = st.read();
    let data_dir = s.general.wechat_data_dir.clone();
    let install_dir = s.general.wechat_install_dir.clone();
    let rows = s.wechat_rows.clone();
    let nickname = s.wechat_nickname.clone();
    let notice = s.wechat_status.clone();
    let armed = s.wechat_delete_armed.clone();
    let busy = s.wechat_busy;
    drop(s);

    rsx! {
        {section("微信路径", rsx! {
            {hint("数据目录填微信「设置 → 文件管理」里的存储路径（xwechat_files，下面应有 all_users\\config）；安装目录填 Weixin.exe 所在目录。路径只存在本机，不进仓库。")}
            div { class: "row inline",
                {field("微信数据目录", data_dir, false, move |e| st.write().general.wechat_data_dir = e.value())}
                {btn("选择目录", false, true, move |_| {
                    if let Some(path) = crate::file_dialog::pick_folder("选择微信数据目录（xwechat_files）") {
                        st.write().general.wechat_data_dir = path.to_string_lossy().to_string();
                        actions::save_wechat_paths(st);
                    }
                })}
            }
            div { class: "row inline",
                {field("微信安装目录", install_dir, false, move |e| st.write().general.wechat_install_dir = e.value())}
                {btn("选择目录", false, true, move |_| {
                    if let Some(path) = crate::file_dialog::pick_folder("选择微信安装目录（Weixin.exe 所在目录）") {
                        st.write().general.wechat_install_dir = path.to_string_lossy().to_string();
                        actions::save_wechat_paths(st);
                    }
                })}
            }
            div { class: "row",
                {btn("保存路径", true, false, move |_| actions::save_wechat_paths(st))}
                {btn("刷新", false, false, move |_| actions::refresh_wechat(st))}
                {btn("打开快照目录", false, false, move |_| actions::open_wechat_dir(st))}
            }
            {status(&notice)}
        })}

        {section("备份当前登录", rsx! {
            {hint("在微信已登录该账号的状态下备份。凭据 = all_users\\config 下 4 个文件，另外存一份当前头像用于认人和快捷方式图标。")}
            div { class: "row inline",
                {field("昵称（用来区分账号）", nickname, false, move |e| st.write().wechat_nickname = e.value())}
                {btn(if busy { "处理中…" } else { "备份当前登录" }, true, false, move |_| actions::wechat_backup(st))}
            }
        })}

        {section("账号快照", rsx! {
            {hint("「登录」会把该账号凭据写回微信并再开一个实例，已有的微信不受影响；「快捷方式」在桌面生成带该账号头像的 .lnk。")}
            if rows.is_empty() {
                {hint("还没有快照：先填好路径，在微信登录要保存的账号，再点「备份当前登录」。")}
            }
            for row in rows {
                {row_view(st, row, armed.clone())}
            }
            div { class: "row",
                {btn("清理残留文件", false, false, move |_| actions::wechat_cleanup(st))}
            }
        })}
    }
}

fn row_view(st: Signal<SettingsState>, row: WeChatRow, armed: Option<String>) -> Element {
    let id_login = row.id.clone();
    let id_shortcut = row.id.clone();
    let id_delete = row.id.clone();
    let confirmed = armed.as_deref() == Some(row.id.as_str());
    let avatar = row.avatar.clone();
    let title = format!("{}（账号 {}）", row.nickname, row.id);
    let meta = format!("{} 个文件 · {}", row.files, row.backup_time);
    let state_text = if row.logged_in { "已登录" } else { "未登录" };
    let dot = if row.logged_in { "dot ok" } else { "dot dim" };

    rsx! {
        div { key: "wechat-{row.id}", class: "row",
            if avatar.is_empty() {
                div { class: "avatar ph", "微" }
            } else {
                img { class: "avatar", src: "{avatar}" }
            }
            div { class: "row-name",
                div { "{title}" }
                div { class: "status-line", span { class: "{dot}" } span { "{state_text} · {meta}" } }
            }
            {btn("登录", true, true, move |_| actions::wechat_restore(st, id_login.clone()))}
            {btn("快捷方式", false, true, move |_| actions::wechat_shortcut(st, id_shortcut.clone()))}
            {btn(if confirmed { "确认删除" } else { "删除" }, confirmed, true, move |_| actions::wechat_delete(st, id_delete.clone()))}
        }
    }
}
