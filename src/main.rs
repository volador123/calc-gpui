#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! GPUI 正式版计算器（Lamina/Arke 风格，键位对齐 Win11 标准型）
//! D3D11 渲染 + DirectWrite 文字（gpui 0.3 + gpui_platform 0.3）

use gpui::{
    div, hsla, linear_color_stop, linear_gradient, px, rgb, size, App, Application, Bounds,
    Context, Div, Hsla, Render, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use gpui::prelude::*;
use gpui_platform::application;

use std::path::PathBuf;

// ==================== 计算核心（与 egui 版逻辑一致） ====================

/// 四则/幂运算符
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl Op {
    fn apply(&self, a: f64, b: f64) -> f64 {
        match self {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div => a / b,
            Op::Pow => a.powf(b),
        }
    }

    fn symbol(&self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "−",
            Op::Mul => "×",
            Op::Div => "÷",
            Op::Pow => "^",
        }
    }
}

/// 结果格式化：10 位小数内裁掉多余的 0
fn fmt_num(x: f64) -> String {
    if !x.is_finite() {
        return "错误".to_string();
    }
    let s = format!("{:.10}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// 千位分组显示（整数部分加逗号）
fn group_digits(s: &str) -> String {
    if s == "错误" || s.is_empty() {
        return s.to_string();
    }
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let (int_part, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(s.len() + int_part.len() / 3);
    out.push_str(sign);
    let n = int_part.chars().count();
    for (idx, ch) in int_part.chars().enumerate() {
        if idx > 0 && (n - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

/// 显示字号自适应：长数字自动缩小，避免溢出
fn display_font_size(s: &str) -> f32 {
    let n = s.chars().count();
    if n <= 9 {
        48.0
    } else if n <= 12 {
        38.0
    } else if n <= 15 {
        30.0
    } else {
        24.0
    }
}

/// 一条历史记录
#[derive(Debug, Clone, PartialEq)]
struct HistoryEntry {
    /// 完整算式，如 "12 + 3"
    expr: String,
    /// 结果文本，如 "15"
    result: String,
}

/// 历史持久化路径：%APPDATA%\calc-gpui\history.txt
fn history_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|base| {
        PathBuf::from(base).join("calc-gpui").join("history.txt")
    })
}

/// 计算器状态机
#[derive(Debug)]
struct Calc {
    display: String,
    lhs: Option<f64>,
    op: Option<Op>,
    /// 下一次输入数字是否重新开始（按过运算符或等号后为 true）
    fresh: bool,
    /// 连按 = 时重复执行的右操作数
    last_rhs: Option<f64>,
    err: bool,
    /// 刚完成一次等号结算（等号后输入新数字应开启新算式）
    settled: bool,
    /// 最近一次成功结算的算式（如 "12 + 3"），供历史记录读取，读取后清空
    last_settled: Option<String>,
}

impl Default for Calc {
    /// 初始显示屏显示 "0"
    fn default() -> Self {
        Self {
            display: "0".to_string(),
            lhs: None,
            op: None,
            fresh: false,
            last_rhs: None,
            err: false,
            settled: false,
            last_settled: None,
        }
    }
}

impl Calc {
    /// 从解析错误状态恢复：清除错误并返回空状态
    fn recover_if_err(&mut self) {
        if self.err {
            *self = Calc::default();
        }
    }

    /// 等号结算后输入新数字：保留显示值开启全新算式（对齐 Win11 语义）
    fn start_new_if_settled(&mut self) {
        if self.settled {
            let display = std::mem::take(&mut self.display);
            *self = Calc {
                display,
                ..Default::default()
            };
            self.fresh = true;
        }
    }

    /// 输入一个数字字符
    fn digit(&mut self, d: char) {
        self.recover_if_err();
        self.start_new_if_settled();
        if self.fresh {
            self.display = d.to_string();
            self.fresh = false;
        } else if self.display == "0" {
            // 避免出现 007 这种前导零
            self.display = d.to_string();
        } else {
            self.display.push(d);
        }
    }

    /// 输入小数点
    fn dot(&mut self) {
        self.recover_if_err();
        self.start_new_if_settled();
        if self.fresh {
            self.display = "0.".to_string();
            self.fresh = false;
        } else if !self.display.contains('.') {
            self.display.push('.');
        }
    }

    /// 设置运算符（若已有未完成的运算则先结算中间结果）
    fn set_op(&mut self, op: Op) {
        self.recover_if_err();
        match (self.lhs, self.op) {
            (Some(lhs), Some(prev)) if !self.fresh => {
                // 连续运算：先算出中间结果
                let rhs: f64 = self.display.parse().unwrap_or(0.0);
                let r = prev.apply(lhs, rhs);
                if r.is_finite() {
                    self.display = fmt_num(r);
                    self.lhs = Some(r);
                } else {
                    self.enter_err();
                    return;
                }
            }
            (Some(lhs), _) => {
                self.lhs = Some(lhs);
            }
            (None, _) => {
                // 开头直接按运算符：把当前显示值作为左操作数
                self.lhs = self.display.parse().ok();
                if self.lhs.is_none() {
                    return;
                }
            }
        }
        self.op = Some(op);
        self.fresh = true;
        self.settled = false;
    }

    /// 按下等号
    fn equals(&mut self) {
        self.recover_if_err();
        match (self.lhs, self.op) {
            (Some(lhs), Some(op)) if !self.fresh => {
                // 常规结算：lhs op rhs
                let rhs: f64 = self.display.parse().unwrap_or(0.0);
                let r = op.apply(lhs, rhs);
                self.last_rhs = Some(rhs);
                self.last_settled =
                    Some(format!("{} {} {}", fmt_num(lhs), op.symbol(), fmt_num(rhs)));
                self.finish(r);
            }
            (Some(lhs), Some(op)) => {
                // 连按 = ：重复上一次运算
                if let Some(rhs) = self.last_rhs {
                    let r = op.apply(lhs, rhs);
                    self.last_settled =
                        Some(format!("{} {} {}", fmt_num(lhs), op.symbol(), fmt_num(rhs)));
                    self.finish(r);
                }
            }
            _ => {}
        }
    }

    /// 结算完成后的状态整理
    fn finish(&mut self, r: f64) {
        if r.is_finite() {
            self.display = fmt_num(r);
            // 保留 lhs 与 op，用于连按 = 重复运算
            self.lhs = Some(r);
            self.fresh = true;
            self.settled = true;
        } else {
            self.enter_err();
        }
    }

    /// 进入错误状态
    fn enter_err(&mut self) {
        self.display = "错误".to_string();
        self.err = true;
        self.lhs = None;
        self.op = None;
        self.last_rhs = None;
        self.fresh = true;
        self.settled = true;
        self.last_settled = None;
    }
}

impl Calc {
    /// 全部清空（C）
    fn clear(&mut self) {
        *self = Calc {
            display: "0".to_string(),
            ..Default::default()
        };
    }

    /// CE：清空当前输入，保留待结算表达式
    fn clear_entry(&mut self) {
        self.recover_if_err();
        self.display = "0".to_string();
        self.fresh = true;
    }

    /// 百分比（%）：当前值除以 100
    fn percent(&mut self) {
        self.recover_if_err();
        if let Ok(v) = self.display.parse::<f64>() {
            self.display = fmt_num(v / 100.0);
        }
    }

    /// 退格（⌫）
    fn backspace(&mut self) {
        self.recover_if_err();
        if !self.fresh && self.display.len() > 1 {
            self.display.pop();
            if self.display == "-" {
                self.display = "0".to_string();
            }
        } else {
            self.display = "0".to_string();
            self.fresh = true;
            self.settled = false;
        }
    }

    /// 一元即时运算（x²、∛、√）：
    /// - 无待结算表达式：直接变换当前值；
    /// - 运算符等待输入中（如 "5 +" 按 x²）：变换显示值并记为待结算右操作数；
    /// - 已输入右操作数（如 "12 + 9" 按 √）：先变换再结算未完成表达式。
    fn apply_unary(&mut self, f: impl Fn(f64) -> f64) {
        self.recover_if_err();
        let Some(v) = self.display.parse::<f64>().ok() else {
            return;
        };
        let r = f(v);
        if !r.is_finite() {
            self.enter_err();
            return;
        }
        if let (Some(lhs), Some(op), false) = (self.lhs, self.op, self.fresh) {
            // 右操作数已输入：一元变换后立即结算
            let r2 = op.apply(lhs, r);
            self.last_rhs = Some(r);
            self.last_settled =
                Some(format!("{} {} {}", fmt_num(lhs), op.symbol(), fmt_num(r)));
            self.finish(r2);
        } else if let (Some(_), Some(_), true) = (self.lhs, self.op, self.fresh) {
            // 运算符等待输入：只变换显示值
            self.display = fmt_num(r);
            self.last_rhs = Some(r);
        } else {
            // 普通状态：直接变换当前值
            self.display = fmt_num(r);
        }
    }

    /// 顶部小字提示：显示"lhs op"等待结算的表达式（刚结算完成时不显示）
    fn pending_expr(&self) -> Option<String> {
        if self.settled || self.err {
            return None;
        }
        match (self.lhs, self.op) {
            (Some(lhs), Some(op)) => Some(format!("{} {}", fmt_num(lhs), op.symbol())),
            _ => None,
        }
    }
}

// ==================== UI（Lamina/Arke 浅色风格） ====================

const BG_TOP: u32 = 0xFCF8F4;
const BG_BOTTOM: u32 = 0xF4EBE4;
const BUTTON: u32 = 0xFFFFFF;
const BUTTON_HOVER: u32 = 0xF6F1EB;
const BUTTON_ACTIVE: u32 = 0xEFE8E0;
const HISTORY_BG: u32 = 0xFBF5EF;
const TEXT: u32 = 0x1F1B17;
const TEXT_WEAK: u32 = 0x8B8178;
const ERR_TEXT: u32 = 0xC42B1C;
const ACCENT: u32 = 0xD2761A;
const ACCENT_HOVER: u32 = 0xC26C12;

/// 一元运算按钮类型
#[derive(Debug, Clone, Copy)]
enum UnaryOp {
    Square,
    Cbrt,
    Sqrt,
}

impl UnaryOp {
    fn run(&self, v: f64) -> f64 {
        match self {
            UnaryOp::Square => v * v,
            UnaryOp::Cbrt => v.cbrt(),
            UnaryOp::Sqrt => v.sqrt(),
        }
    }
}

/// 按键动作
#[derive(Debug, Clone, Copy)]
enum KeyAction {
    Digit(char),
    Dot,
    Op(Op),
    Equals,
    Clear,
    ClearEntry,
    Percent,
    Backspace,
    Unary(UnaryOp),
    ToggleHistory,
}

struct CalcView {
    calc: Calc,
    /// 历史记录（新的在前，最多 100 条）
    history: Vec<HistoryEntry>,
    /// 历史面板是否展开
    show_history: bool,
}

impl CalcView {
    fn press(&mut self, a: KeyAction, cx: &mut Context<Self>) {
        match a {
            KeyAction::Digit(d) => self.calc.digit(d),
            KeyAction::Dot => self.calc.dot(),
            KeyAction::Op(op) => self.calc.set_op(op),
            KeyAction::Equals => {
                self.calc.equals();
                // 等号成功结算：记入历史（expr 从 last_settled 取，result 取当前显示值）
                if let Some(expr) = self.calc.last_settled.take() {
                    let entry = HistoryEntry {
                        expr,
                        result: self.calc.display.clone(),
                    };
                    if self.history.first() != Some(&entry) {
                        self.history.insert(0, entry);
                        if self.history.len() > 100 {
                            self.history.truncate(100);
                        }
                        self.save_history();
                    }
                }
            }
            KeyAction::Clear => self.calc.clear(),
            KeyAction::ClearEntry => self.calc.clear_entry(),
            KeyAction::Percent => self.calc.percent(),
            KeyAction::Backspace => self.calc.backspace(),
            KeyAction::Unary(u) => {
                let f = match u {
                    UnaryOp::Square => |v: f64| v * v,
                    UnaryOp::Cbrt => f64::cbrt,
                    UnaryOp::Sqrt => f64::sqrt,
                };
                self.calc.apply_unary(f);
            }
            KeyAction::ToggleHistory => self.show_history = !self.show_history,
        }
        cx.notify();
    }
}

impl CalcView {
    /// 历史写盘（"expr = result" 逐行，新的在前）
    fn save_history(&self) {
        let Some(path) = history_file() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut body = String::new();
        for e in &self.history {
            body.push_str(&e.expr);
            body.push_str(" = ");
            body.push_str(&e.result);
            body.push('\n');
        }
        let _ = std::fs::write(&path, body);
    }

    /// 启动时从磁盘恢复历史
    fn load_history(&mut self) {
        let Some(path) = history_file() else { return };
        let Ok(body) = std::fs::read_to_string(&path) else { return };
        // 文件里新的在前，恢复时倒序压入使新的仍在 Vec 头部
        for line in body.lines().rev() {
            if let Some((expr, result)) = line.split_once(" = ") {
                self.history.push(HistoryEntry {
                    expr: expr.to_string(),
                    result: result.to_string(),
                });
            }
        }
    }

    /// 从历史回填：把结果设为当前显示值，开启新算式
    fn recall(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(e) = self.history.get(idx) {
            if e.result.parse::<f64>().is_ok() {
                self.calc = Calc {
                    display: e.result.clone(),
                    ..Default::default()
                };
                self.show_history = false;
                cx.notify();
            }
        }
    }
}

/// 一层柔光斑圆环
fn glow_ring(left: f32, top: f32, size: f32, color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .size(px(size))
        .rounded_full()
        .bg(color)
}

/// 同心圆衰减柔光斑（对齐 egui 版 paint_frosted_bg：5 环、外淡内浓）
fn glow_blobs(w: f32, h: f32) -> Vec<Div> {
    // 右上桃色、左下玫瑰（与 egui 版同色同位同比例）
    let blobs = [
        (w - w * 0.18, h * 0.16, h * 0.55, hsla(0.083, 0.76, 0.79, 1.), 95.0 / 255.0),
        (w * 0.15, h - h * 0.15, h * 0.45, hsla(0.036, 0.5, 0.835, 1.), 70.0 / 255.0),
    ];
    let rings = 5usize;
    let mut out = Vec::new();
    for (cx, cy, max_r, color, base_a) in blobs {
        // 外→内绘制，内环叠在上班族上（与 egui circle_filled 顺序一致）
        for i in (1..=rings).rev() {
            let t = i as f32 / rings as f32;
            let alpha = base_a * (1.0 - t);
            if alpha <= 0.001 {
                continue;
            }
            let r = max_r * t;
            let c = Hsla { h: color.h, s: color.s, l: color.l, a: alpha };
            out.push(glow_ring(cx - r, cy - r, r * 2.0, c));
        }
    }
    out
}

impl Render for CalcView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let err = self.calc.err;
        let display = group_digits(&self.calc.display);
        let fsize = display_font_size(&self.calc.display);
        let pending = self.calc.pending_expr();
        let show_hist = self.show_history;

        // 6 行键位（对齐 Win11 标准型 / egui 版）
        let rows: Vec<Vec<(&str, KeyAction)>> = vec![
            vec![
                ("%", KeyAction::Percent),
                ("CE", KeyAction::ClearEntry),
                ("C", KeyAction::Clear),
                ("⌫", KeyAction::Backspace),
            ],
            vec![
                ("x²", KeyAction::Unary(UnaryOp::Square)),
                ("∛x", KeyAction::Unary(UnaryOp::Cbrt)),
                ("√x", KeyAction::Unary(UnaryOp::Sqrt)),
                ("÷", KeyAction::Op(Op::Div)),
            ],
            vec![
                ("7", KeyAction::Digit('7')),
                ("8", KeyAction::Digit('8')),
                ("9", KeyAction::Digit('9')),
                ("×", KeyAction::Op(Op::Mul)),
            ],
            vec![
                ("4", KeyAction::Digit('4')),
                ("5", KeyAction::Digit('5')),
                ("6", KeyAction::Digit('6')),
                ("−", KeyAction::Op(Op::Sub)),
            ],
            vec![
                ("1", KeyAction::Digit('1')),
                ("2", KeyAction::Digit('2')),
                ("3", KeyAction::Digit('3')),
                ("+", KeyAction::Op(Op::Add)),
            ],
            vec![
                ("x^y", KeyAction::Op(Op::Pow)),
                ("0", KeyAction::Digit('0')),
                (".", KeyAction::Dot),
                ("=", KeyAction::Equals),
            ],
        ];

        let view_w = 390.0;
        let view_h = 620.0;
        let glow = glow_blobs(view_w, view_h);

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(linear_gradient(
                160.,
                linear_color_stop(rgb(BG_TOP), 0.),
                linear_color_stop(rgb(BG_BOTTOM), 1.),
            ))
            .children(glow)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .size_full()
                    .px_2()
                    .pt_2()
                    .pb_3()
                    .gap_1()
                    // 顶栏：历史切换按钮
                    .child(
                        div().flex().justify_end().child(
                            div()
                                .id("btn_history")
                                .px_2()
                                .py_1()
                                .rounded(px(4.))
                                .text_size(px(14.))
                                .text_color(rgb(TEXT_WEAK))
                                .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.press(KeyAction::ToggleHistory, cx);
                                }))
                                .child(if show_hist { "› 键区" } else { "☰ 历史" }),
                        ),
                    )
                    // 显示区：pending 小字 + 主显示行
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .pt_2()
                            .pb_2()
                            .child(
                                div()
                                    .text_color(rgb(TEXT_WEAK))
                                    .text_size(px(17.))
                                    .child(pending.unwrap_or_else(|| " ".to_string())),
                            )
                            .child(
                                div()
                                    .text_color(if err { rgb(ERR_TEXT) } else { rgb(TEXT) })
                                    .text_size(px(fsize))
                                    .child(display),
                            ),
                    )
                    // 键区：6 行 × 4 列
                    .child(
                        div().flex().flex_col().flex_1().gap_2().children(
                            rows.into_iter().map(|row| {
                                div().flex().flex_1().gap_2().children(
                                    row.into_iter().map(|(label, action)| {
                                        let accent = label == "=";
                                        let big = matches!(
                                            label,
                                            "7" | "8" | "9" | "4" | "5" | "6" | "1" | "2" | "3"
                                                | "0" | "÷" | "×" | "−" | "+" | "=" | "."
                                        );
                                        let is_backspace = label == "⌫";
                                        // ⌫ (U+232B)：Segoe UI Symbol 有此字形，DirectWrite 可稳定匹配；
                                        // Segoe Fluent Icons 的 E74F 经 gpui 回退后渲染成怪字形，不用
                                        let glyph: SharedString = if is_backspace {
                                            "⌫".into()
                                        } else {
                                            label.into()
                                        };
                                        div()
                                            .id(SharedString::from(format!("btn_{label}")))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_1()
                                            .rounded(px(4.))
                                            .text_size(px(if big { 21. } else { 17. }))
                                            .when(is_backspace, |d| {
                                                d.font_family("Segoe UI Symbol")
                                            })
                                            .text_color(if accent {
                                                rgb(0xFFFFFF)
                                            } else {
                                                rgb(TEXT)
                                            })
                                            .bg(rgb(if accent { ACCENT } else { BUTTON }))
                                            .hover(|s| {
                                                s.bg(rgb(if accent { ACCENT_HOVER } else { BUTTON_HOVER }))
                                            })
                                            .active(|s| s.bg(rgb(if accent { 0xB2620E } else { BUTTON_ACTIVE })))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.press(action, cx);
                                            }))
                                            .child(glyph)
                                    }),
                                )
                            }),
                        ),
                    )
                    // 历史侧栏（覆盖右侧，同 egui 版交互：点击条目回填结果）
                    .children(if show_hist {
                        let items: Vec<_> = self
                            .history
                            .iter()
                            .enumerate()
                            .take(24)
                            .map(|(idx, e)| {
                                let expr = e.expr.clone();
                                let result = e.result.clone();
                                div()
                                    .id(SharedString::from(format!("hist_{idx}")))
                                    .w_full()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(4.))
                                    .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.recall(idx, cx);
                                    }))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div().text_size(px(12.)).text_color(rgb(TEXT_WEAK)).child(expr),
                                    )
                                    .child(
                                        div().text_size(px(15.)).text_color(rgb(TEXT)).child(result),
                                    )
                            })
                            .collect();
                        Some(
                            div()
                                .absolute()
                                .top(px(34.))
                                .right(px(12.))
                                .bottom(px(12.))
                                .w(px(190.))
                                .rounded(px(6.))
                                .bg(rgb(HISTORY_BG))
                                .overflow_hidden()
                                .p_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div().text_size(px(16.)).text_color(rgb(TEXT)).child("历史记录"),
                                        )
                                        .child(
                                            div()
                                                .id("btn_clearhist")
                                                .px_2()
                                                .py_1()
                                                .rounded(px(4.))
                                                .text_size(px(13.))
                                                .text_color(rgb(TEXT_WEAK))
                                                .hover(|s| s.bg(rgb(BUTTON_HOVER)))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.history.clear();
                                                    this.save_history();
                                                    cx.notify();
                                                }))
                                                .child("清空"),
                                        ),
                                )
                                .child(if items.is_empty() {
                                    div().text_size(px(13.)).text_color(rgb(TEXT_WEAK)).child("暂无记录")
                                } else {
                                    div().flex().flex_col().flex_1().overflow_hidden().gap_1().children(items)
                                }),
                        )
                    } else {
                        None
                    })
            )
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(390.), px(620.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("计算器".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| {
                let mut view = CalcView {
                    calc: Calc::default(),
                    history: Vec::new(),
                    show_history: false,
                };
                view.load_history();
                cx.new(|_| view)
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
