//! 静态浅色镜像：用真实转换器把三份子应用 CSS 转成浅色，套到还原 DOM 上，
//! 便于在浏览器里核对观感（agent shell 内 WebView2 起不来，真机截图不可靠）。


fn css_from(src: &str) -> &str {
    let a = src.find("r#\"").unwrap() + 3;
    let b = src[a..].find("\"#;").unwrap() + a;
    &src[a..b]
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

fn frame(title: &str, dark_css: &str, light_css: &str, body: &str, w: u32, h: u32) -> String {
    let one = |css: &str| -> String {
        format!(
            "<style>html,body{{margin:0}}body{{width:{w}px;height:{h}px;transform:scale(.5);transform-origin:0 0;overflow:hidden}}{css}</style>{body}"
        )
    };
    format!(
        "<div class='col'><h4>{title}</h4>\
         <div class='pair'><div class='cell'><div class='tag'>深色（现状）</div><iframe sandbox='' style='width:{}px;height:{}px' srcdoc='{}'></iframe></div>\
         <div class='cell'><div class='tag'>浅色（转换后）</div><iframe sandbox='' style='width:{}px;height:{}px' srcdoc='{}'></iframe></div></div></div>",
        (w as f32 * 0.5) as u32, (h as f32 * 0.5) as u32, esc(&one(dark_css)),
        (w as f32 * 0.5) as u32, (h as f32 * 0.5) as u32, esc(&one(light_css)),
    )
}

fn main() {
    let settings = css_from(include_str!("../../settings-ui/src/style.rs"));
    let quick = css_from(include_str!("../../quick-panel/src/style.rs"));
    let calendar = css_from(include_str!("../../calendar-app/src/style.rs"));
    // 用真实注入路径（含 COMMON_STYLE 的标题栏/滚动条样式），和线上一致。
    let sd = astrabar_ui_style::with_local(settings);
    let sl = astrabar_ui_style::with_local_mode(settings, true);
    let qd = astrabar_ui_style::with_local(quick);
    let ql = astrabar_ui_style::with_local_mode(quick, true);
    let cd = astrabar_ui_style::with_local(calendar);
    let cl = astrabar_ui_style::with_local_mode(calendar, true);

    let settings_body = r#"
<div class="shell">
  <div class="titlebar"><span class="tb-title">星坞 设置</span><span class="tb-spacer"></span><button class="tb-btn">─</button><button class="tb-btn close">×</button></div>
  <div class="app">
  <div class="sidebar">
    <div class="brand">星坞</div>
    <button class="nav active">常规</button>
    <button class="nav">顶部胶囊</button>
    <button class="nav">Dock</button>
    <button class="nav">天气</button>
    <button class="nav">邮箱</button>
    <div class="sidebar-foot">星坞 1.0 · 已就绪</div>
  </div>
  <div class="main">
    <div class="scroll">
      <div class="section"><h3>系统</h3>
        <label class="toggle"><span class="switch on"></span><span class="toggle-text"><b>接管 Win 键</b><span>单独按 Win 打开开始菜单</span></span></label>
      </div>
      <div class="section"><h3>明暗主题</h3>
        <div class="hint">作用于所有窗口：顶部胶囊、Dock、开始菜单与各个子窗口。</div>
        <div class="grid2"><button class="btn">跟随系统</button><button class="btn">深色</button><button class="btn active">浅色</button></div>
      </div>
      <div class="section"><h3>顶部胶囊模块</h3>
        <label class="toggle"><span class="switch on"></span><span class="toggle-text"><b>天气</b><span>顶部胶囊显示实时天气模块</span></span></label>
        <label class="toggle"><span class="switch on"></span><span class="toggle-text"><b>邮箱</b><span>有未读时在胶囊显示邮箱芯片</span></span></label>
      </div>
    </div>
    <div class="footer"><span class="notice">配置修改后点「应用」保存</span><button class="btn">还原</button><button class="btn active">应用</button><button class="btn">关闭</button></div>
  </div>
  </div>
</div>"#;

    let quick_body = r#"
<div class="app">
  <div class="title-row"><b style="font-size:16px">快速设置</b><button class="icon-btn">×</button></div>
  <div class="grid2">
    <div class="card"><div>☀ 亮度 <span>90%</span></div><input type="range" min="0" max="100" value="90" style="width:100%"></div>
    <div class="card"><div>🔊 音量 <span>90%</span></div><input type="range" min="0" max="100" value="90" style="width:100%"></div>
  </div>
  <div class="section"><div>⚡ 电源模式 <span>已接电源 · 100%</span></div>
    <div class="seg"><button>最佳能效</button><button>平衡</button><button class="on">最佳性能</button></div>
  </div>
  <div class="section"><div>📶 Wi-Fi <span>xadj31-scg-102</span></div>
    <div class="net-list">
      <div class="net">▥ xadj31-scg-102 <span>已连接 90%</span></div>
      <div class="net">▥ TP-LINK_EF44 <span>🔒 80%</span></div>
      <div class="net">▥ 谷恒簇 <span>🔒 60%</span></div>
      <div class="net">▥ Xiaomi_201 <span>🔒 40%</span></div>
    </div>
  </div>
  <div class="hint">正在扫描 Wi-Fi...</div>
</div>"#;

    let calendar_body = r#"
<div class="app">
  <div class="head"><b>星坞 日历</b><span>● 同步成功 · 1 条日程 / 0 条任务 · 同步于 12-13 20:12</span></div>
  <div class="toolbar"><button class="navbtn">‹</button><b>2026年12月</b><button class="navbtn">›</button><button class="today">今天</button><input placeholder="搜索标题或内容" style="margin-left:auto"></div>
  <div class="grid">
    <div class="cell blank"></div><div class="cell blank"></div><div class="cell blank"></div><div class="cell blank"></div><div class="cell blank"></div><div class="cell blank"></div><div class="cell blank"></div>
    <div class="cell other"><b>7</b><span>大雪</span></div><div class="cell"><b>8</b><span>三十</span></div><div class="cell"><b>9</b><span>冬月</span></div><div class="cell"><b>10</b><span>初二</span></div><div class="cell has-task"><b>11</b><span>初三</span></div><div class="cell"><b>12</b><span>初四</span></div><div class="cell"><b>13</b><span>初五</span></div>
    <div class="cell"><b>14</b><span>初六</span></div><div class="cell has-event"><b>15</b><span>初七</span></div><div class="cell"><b>16</b><span>初八</span></div><div class="cell"><b>17</b><span>初九</span></div><div class="cell"><b>18</b><span>初十</span></div><div class="cell"><b>19</b><span>十一</span></div><div class="cell"><b>20</b><span>十二</span></div>
    <div class="cell"><b>21</b><span>十三</span></div><div class="cell"><b>22</b><span>冬至</span></div><div class="cell"><b>23</b><span>十五</span></div><div class="cell has-event"><b>24</b><span>平安夜</span></div><div class="cell"><b>25</b><span>圣诞节</span></div><div class="cell"><b>26</b><span>十八</span></div><div class="cell"><b>27</b><span>十九</span></div>
  </div>
  <div class="lunar"><b>农历 · 黄历</b><span>2026-12-13 星期日</span><div>丙午年冬月初五</div><div>宜　祭祀·开光·理发·整手足甲·安床·作灶·扫舍·教牛马</div><div>忌　伐木·纳畜·破土·安葬·开生坟·嫁娶·开市·交易·作梁</div></div>
</div>"#;

    let html = format!(
        r#"<!doctype html><meta charset="utf-8"><style>
body{{margin:0;background:#2a2a30;font-family:"Microsoft YaHei",sans-serif;color:#eee;padding:18px}}
h4{{margin:0 0 10px}}.col{{margin-bottom:26px}}
.pair{{display:flex;gap:18px}}.cell{{background:#3a3a42;padding:24px 8px 8px;border-radius:8px;position:relative}}
.tag{{position:absolute;top:6px;left:10px;font-size:12px;color:#ddd}}
iframe{{border:0;display:block;background:#fff}}
</style>
<h3>浅色主题静态镜像（左：现状深色　右：转换后浅色）</h3>
{}
{}
{}
"#,
        frame("日历", &cd, &cl, calendar_body, 1000, 560),
        frame("快速设置", &qd, &ql, quick_body, 500, 680),
        frame("设置 · 常规（自绘标题栏）", &sd, &sl, settings_body, 1000, 720),
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/light-preview.html");
    std::fs::write(&path, html).expect("write preview");
    println!("wrote {}", path.display());
}
