use super::*;

/// 固定应用按 4 列排，图标相应缩小：单行 4 个更像启动器，390~420 宽的面板一屏能放 12 个。
pub const PIN_COLS: usize = 4;
/// 最多 3 行（12 个固定项），再多就超出一屏信息密度。
pub const PIN_ROWS_MAX: usize = 3;

const CELL_GAP: f32 = 10.0;
const CELL_H: f32 = 76.0;
pub const TITLE_H: f32 = 24.0;
pub const LABEL_H: f32 = 16.0;
const EXP_H: f32 = 40.0;
const ROW_H: f32 = 34.0;
/// 「所有应用」列表固定 7 行视口，滚动看其余；高度固定，布局不随条目数抖动。
const LIST_H: f32 = ROW_H * 7.0;
const FOOT_H: f32 = 36.0;
const FOOT_GAP: f32 = 10.0;

/// 一帧的完整版面（设计像素）。`height` 由内容累加得出，窗口尺寸取自它。
pub struct MenuLayout {
    pub height: f32,
    pub title_y: f32,
    pub label_y: f32,
    /// (卡片, 固定项下标)。最后一行不足 3 个时整行居中。
    pub cells: Vec<(HBox, usize)>,
    pub expander: HBox,
    /// 展开态的列表视口；收起为 None。
    pub list: Option<HBox>,
    pub divider_y: f32,
    pub footer: Vec<(HBox, PowerAction)>,
}

impl MenuLayout {
    pub fn app_rows(&self) -> usize {
        if self.list.is_some() { (LIST_H / ROW_H) as usize } else { 0 }
    }

    /// 第 index 个可见列表行的矩形（已展开且已定位才有效）。
    pub fn app_row(&self, index: usize) -> Option<HBox> {
        let list = self.list?;
        Some(HBox { x: list.x, y: list.y + index as f32 * ROW_H, w: list.w, h: ROW_H })
    }
}

impl StartMenuWindow {
    /// 固定项占几行（0 表示没有固定项，连标题都不画）。
    pub fn pin_rows(&self) -> usize {
        self.pins.len().min(PIN_COLS * PIN_ROWS_MAX).div_ceil(PIN_COLS)
    }

    pub fn layout(&self) -> MenuLayout {
        let cols = PIN_COLS as f32;
        let usable = MENU_W - PAD * 2.0;
        let cell_w = (usable - CELL_GAP * (cols - 1.0)) / cols;

        let title_y = PAD;
        let label_y = title_y + TITLE_H + 6.0;

        let total = self.pins.len().min(PIN_COLS * PIN_ROWS_MAX);
        let rows = total.div_ceil(PIN_COLS);
        let grid_y = if rows > 0 { label_y + LABEL_H + 10.0 } else { label_y };

        let mut cells = Vec::with_capacity(total);
        // 宫格固定从左往右流，最后一行不满也不居中：列对齐（同一列图标竖向成行）
        // 比「单个图标孤零零浮在中间」更像启动器。
        for row in 0..rows {
            let n = (total - row * PIN_COLS).min(PIN_COLS);
            for c in 0..n {
                cells.push((
                    HBox {
                        x: PAD + c as f32 * (cell_w + CELL_GAP),
                        y: grid_y + row as f32 * CELL_H,
                        w: cell_w,
                        h: CELL_H,
                    },
                    row * PIN_COLS + c,
                ));
            }
        }

        let exp_y = grid_y + rows as f32 * CELL_H + if rows > 0 { 14.0 } else { 0.0 };
        let expander = HBox { x: PAD, y: exp_y, w: usable, h: EXP_H };

        let list = self.expanded.then_some(HBox {
            x: PAD,
            y: exp_y + EXP_H + 8.0,
            w: usable,
            h: LIST_H,
        });

        let content_bottom = list.map(|l| l.y + l.h).unwrap_or(expander.y + expander.h);
        let divider_y = content_bottom + 14.0;
        let foot_y = divider_y + 12.0;

        let btn_w = (usable - FOOT_GAP * 3.0) / 4.0;
        let footer = [
            PowerAction::Settings,
            PowerAction::Shutdown,
            PowerAction::Restart,
            PowerAction::Lock,
        ]
        .iter()
        .enumerate()
        .map(|(i, action)| {
            (
                HBox { x: PAD + i as f32 * (btn_w + FOOT_GAP), y: foot_y, w: btn_w, h: FOOT_H },
                *action,
            )
        })
        .collect();

        MenuLayout {
            height: foot_y + FOOT_H + PAD,
            title_y,
            label_y,
            cells,
            expander,
            list,
            divider_y,
            footer,
        }
    }
}
