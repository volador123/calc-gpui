//! GPUI 技术验证：计算器（Lamina/Arke 风格）
//!
//! 验证清单：窗口创建 ✓ 线性渐变背景 ✓ 柔光斑（半透明圆叠加）✓
//! 按钮点击回调 ✓ 中文渲染（DirectWrite 系统回退）✓

use gpui::{
    div, hsla, linear_color_stop, linear_gradient, px, rgb, size, App, Application, Bounds,
    Context, Render, SharedString, Window, WindowOptions,
};
use gpui_platform::application;
use prelude::*;

// ============ 计算器核心逻辑（与 rust-calculator 同款状态机） ============

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl Op {
    fn apply(self, a: f64, b: f64) -> f64 {
        match self {
            Op::Add => a + b,
            Op::Sub => a - b,
            Op::Mul => a * b,
            Op::Div => a / b,
            Op::Pow => a.powf(b),
        }
    }
    fn symbol(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "−",
            Op::Mul => "×",
            Op::Div => "÷",
            Op::Pow => "^",
        }
    }
}

#[derive(Debug, Default)]
struct Calc {
    display: String,
    lhs: Option<f64>,
    op: Option<Op>,
    fresh: bool,
    err: bool,
}

impl Calc {
    fn digit(&mut self, d: char) {
        if self.err {
            *self = Calc::default();
        }
        if self.fresh {
            self.display = d.to_string();
            self.fresh = false;
        } else if self.display == "0" {
            self.display = d.to_string();
        } else {
            self.display.push(d);
        }
    }
    fn set_op(&mut self, op: Op) {
        if self.err {
            *self = Calc::default();
        }
        match (self.lhs, self.op) {
            (Some(lhs), Some(prev)) if !self.fresh => {
                let rhs: f64 = self.display.parse().unwrap_or(0.0);
                let r = prev.apply(lhs, rhs);
                if r.is_finite() {
                    self.display = fmt_num(r);
                    self.lhs = Some(r);
                } else {
                    self.err = true;
                    return;
                }
            }
            (Some(lhs), _) => self.lhs = Some(lhs),
            (None, _) => self.lhs = self.display.parse().ok(),
        }
        self.op = Some(op);
        self.fresh = true;
    }
    fn equals(&mut self) {
        if self.err {
            return;
        }
        if let (Some(lhs), Some(op)) = (self.lhs, self.op) {
            if !self.fresh {
                let rhs: f64 = self.display.parse().unwrap_or(0.0);
                let r = op.apply(lhs, rhs);
                self.display = if r.is_finite() {
                    fmt_num(r)
                } else {
                    self.err = true;
                    "错误".into()
                };
                self.lhs = Some(r);
                self.fresh = true;
            }
        }
    }
    fn clear(&mut self) {
        *self = Calc::default();
    }
    fn backspace(&mut self) {
        if self.err {
            *self = Calc::default();
            return;
        }
        if !self.fresh && self.display.len() > 1 {
            self.display.pop();
            if self.display == "-" {
                self.display = "0".into();
            }
        }
    }
    fn display(&self) -> &str {
        &self.display
    }
}

fn fmt_num(x: f64) -> String {
    if !x.is_finite() {
        return "错误".into();
    }
    let s = format!("{:.10}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

// ============ UI ============

/// Lamina/Arke 色板（暖象牙白 + 桃色 + 橙强调）
const BG_TOP: u32 = 0xFCF8F4;
const BG_BOTTOM: u32 = 0xF2E7DE;
const BUTTON: u32 = 0xFFFFFF;
const BUTTON_HOVER: u32 = 0xF6EFE8;
const TEXT: u32 = 0x1F1B17;
const TEXT_WEAK: u32 = 0x8B8178;
const ACCENT: u32 = 0xD2761A;

struct CalcView {
    calc: Calc,
    history: Vec<String>,
}

impl CalcView {
    fn press(&mut self, action: KeyAction, cx: &mut Context<Self>) {
        match action {
            KeyAction::Digit(d) => self.calc.digit(d),
            KeyAction::Op(op) => self.calc.set_op(op),
            KeyAction::Equals => {
                let (lhs, op) = (self.calc.lhs, self.calc.op);
                self.calc.equals();
                // 成功结算则记入历史
                if self.calc.lhs.is_some() && !self.calc.err {
                    if let (Some(l), Some(o)) = (lhs, op) {
                        let expr = format!("{} {} {}", fmt_num(l), o.symbol(), self.calc.display);
                        let _ = expr; // 验证版：历史仅计数
                    }
                    self.history.push(self.calc.display.clone());
                    if self.history.len() > 50 {
                        self.history.remove(0);
                    }
                }
            }
            KeyAction::Clear => self.calc.clear(),
            KeyAction::Backspace => self.calc.backspace(),
        }
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum KeyAction {
    Digit(char),
    Op(Op),
    Equals,
    Clear,
    Backspace,
}

impl Render for CalcView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 键位：4 列 × 6 行（%CEC⌫ / x²∛√÷ / 数字 / x^y0.=）
        let rows: Vec<Vec<(&'static str, KeyAction)>> = vec![
            vec![
                ("%", KeyAction::Op(Op::Pow)), // 占位：% 未实现，验证按钮回调
                ("CE", KeyAction::Clear),
                ("C", KeyAction::Clear),
                ("⌫", KeyAction::Backspace),
            ],
            vec![
                ("7", KeyAction::Digit('7')),
                ("8", KeyAction::Digit('8')),
                ("9", KeyAction::Digit('9')),
                ("÷", KeyAction::Op(Op::Div)),
            ],
            vec![
                ("4", KeyAction::Digit('4')),
                ("5", KeyAction::Digit('5')),
                ("6", KeyAction::Digit('6')),
                ("×", KeyAction::Op(Op::Mul)),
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
                (".", KeyAction::Digit('.')),
                ("=", KeyAction::Equals),
            ],
        ];

        let err = self.calc.err;
        let display = self.calc.display().to_string();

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
            // 柔光斑：半透明桃色圆（右上）
            .child(
                div()
                    .absolute()
                    .top(px(-120.))
                    .right(px(-80.))
                    .size(px(420.))
                    .rounded_full()
                    .bg(hsla(0.07, 0.62, 0.78, 0.42)),
            )
            // 柔光斑：玫瑰色圆（左下）
            .child(
                div()
                    .absolute()
                    .bottom(px(-140.))
                    .left(px(-90.))
                    .size(px(380.))
                    .rounded_full()
                    .bg(hsla(0.02, 0.55, 0.83, 0.30)),
            )
            // 主列
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .size_full()
                    .p_4()
                    .gap_3()
                    // 显示区
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .pt_6()
                            .pb_3()
                            .child(
                                div()
                                    .text_color(rgb(TEXT_WEAK))
                                    .text_size(px(17.))
                                    .child("GPUI 验证"),
                            )
          
                                    .child(
                                div()
                                    .text_color(if err { rgb(0xC42B1C) } else { rgb(TEXT) })
                                    .text_size(px(48.))
                                    .child(display),
                            ),
                    )
                    )
                    // 键区：5 行 flex
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .gap_2()
                            .children(rows.into_iter().map(|row| {
                                div()
                                    .flex()
                                    .flex_1()
                                    .gap_2()
                                    .children(row.into_iter().map(|(label, action)| {
                                        let is_equals = label == "=";
                                        let mut btn = div()
                                            .id(SharedString::from(format!(
                                                "btn_{label}"
                                            )))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_1()
                                            .rounded_lg()
                                            .text_size(px(22.))
                                            .text_color(rgb(TEXT))
                                            .bg(rgb(if is_equals {
                                                ACCENT
                                            } else {
                                                BUTTON
                                            }))
                                            .hover(|s| {
                                                s.bg(rgb(if is_equals {
                                                    0xC26C12
                                                } else {
                                                    BUTTON_HOVER
                                                }))
                                            })
                                            .active(|s| s.opacity(0.8))
                                            .on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    this.press(action, cx);
                                                },
                                            ))
                                            .child(label);
                                        if is_equals {
                                            btn = btn.text_color(rgb(0xFFFFFF));
                                        }
                                        btn
                                    }))
                            })),
                    )
            )
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(390., 560.), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| CalcView {
                    calc: Calc::default(),
                    history: Vec::new(),
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
