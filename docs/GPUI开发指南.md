# GPUI (0.3) Windows 开发指南

> 来源：calc-gpui（GPUI 版计算器）从零验证到 v0.1.0 正式发布的完整实战记录。
> 所有结论均为实测验证，非文档抄录。发布日期：2026-12-31。

## 1. 技术选型结论

| 指标 | egui 0.33 (rust-calculator) | GPUI 0.3 (calc-gpui) |
|---|---|---|
| exe 体积 | 6.52 MB | **5.74 MB**（-12%） |
| zip 体积 | 3.2 MB | **2.56 MB**（-20%） |
| 内存 WorkingSet | 371 MB | **83.5 MB**（-77%） |
| 内存 Private | ~ | 70.7 MB |
| 渲染后端 | egui + wgpu | **D3D11 + DirectWrite** |
| 中文渲染 | 内置字体 | DirectWrite 系统字体，清晰 |

- GPUI 0.3 是**独立 crates**（非 Zed 主仓）：`gpui 0.3.0`（核心）+ `gpui_platform 0.3.0`（平台入口）+ `gpui_renderer_d3d11`（Windows 渲染）。
- WorkingSet 里约 30-40MB 是 D3D11/显卡驱动映射的共享页，Private 70.7MB 才是真实独占。Win11 自带计算器实际也在 100MB 上下，GPUI 已是同水平。
- 许可证：gpui 0.3 独立版为 Apache-2.0，可商用（Arke 主仓是 AGPL，勿混淆）。

## 2. 依赖与入口（Cargo.toml / main 函数骨架）

```toml
[dependencies]
gpui = "0.3.0"
gpui_platform = "0.3.0"

[profile.release]
opt-level = "z"
panic = "abort"
# 可叠加 lto/strip/codegen-units=1

[build-dependencies]
winresource = "0.1"   # exe 图标 + 版本信息嵌入
```

```rust
use gpui::{div, px, size, App, Application, Bounds, Context, Render,
           TitlebarOptions, Window, WindowBounds, WindowOptions};
use gpui::prelude::*;                 // ⚠️ 见 §3.1
use gpui_platform::application;       // application() 入口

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
            |_, cx| cx.new(|_| MyApp::default()),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
```

## 3. 关键 API 与踩坑清单（每条都真实翻过车）

### 3.1 prelude 是 gpui 的内部模块
```rust
use prelude::*;        // ❌ E0432 unresolved import `prelude`
use gpui::prelude::*;  // ✅（FluentBuilder/.when() 等在这里）
```

### 3.2 size()/Bounds 参数必须 px() 包裹
```rust
Bounds::centered(None, size(390., 560.), cx)          // ❌ E0308 expected Pixels
Bounds::centered(None, size(px(390.), px(560.)), cx)  // ✅
```

### 3.3 显式导入 WindowBounds / TitlebarOptions
`WindowOptions` 的字段类型不在 prelude 自动带出，漏导入直接 E0433。

### 3.4 derive(Default) 的 String 是空串——"初始 display 必须 0" 坑在 GPUI 同样存在
与 egui 版同款铁律：凡是"显示屏初始值"语义的 String，必须手写 `impl Default` 给 `"0"`。

### 3.5 按钮交互三件套
```rust
div()
    .id(SharedString::from("btn_5"))   // 可点击元素必须有 id
    .hover(|s| s.bg(rgb(BUTTON_HOVER)))
    .active(|s| s.bg(rgb(BUTTON_ACTIVE)))
    .on_click(cx.listener(move |this, _event, _window, cx| {
        this.press(action, cx);        // action 需 Copy，move 闭包捕获
    }))
    .child("5")
```
- `cx.listener` 签名：`move |this, event, window, cx|`（4 参数）。
- 状态变更后必须 `cx.notify()` 触发重绘。

### 3.6 条件构建用 .when()（FluentBuilder）
```rust
.when(is_backspace, |d| d.font_family("Segoe UI Symbol"))
```

### 3.7 rounded() 接受自定义像素
宏生成的 `rounded()` 签名是 `impl Clone + Into<AbsoluteLength>`，`rounded(px(4.))` 合法；`rounded_lg` 等是预设后缀。

### 3.8 ⌫ 字形渲染坑（重要）
- `⌫` (U+232B) 裸文本经 DirectWrite fallback → 怪字形；
- `font_family("Segoe Fluent Icons")` + E74F 私有区码位 → 回退后渲染成"◁×"静音样怪符；
- ✅ **正确做法**：`⌫` 文本 + `.font_family("Segoe UI Symbol")`（标准系统字体，含 U+232B，DirectWrite 稳定匹配）。

### 3.9 Release 必须隐藏控制台黑窗
Rust 默认 console 子系统，双击 exe 会带黑窗。首行加：
```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
```
（debug 保留控制台，便于看 stderr 日志。）

### 3.10 图标与版本信息（winresource）
egui 版同款 build.rs 直接复用；ICO 必须多尺寸（16/32/48/128）显式编码。CI 的 MSVC runner 自带 rc.exe，嵌入正常。

### 3.11 背景柔光斑：同心圆衰减复刻法
GPUI 没有径向渐变，平涂单圆是硬边。复刻 egui 版柔光斑的方案：
```rust
// 5 环同心圆，外→内绘制（内环叠上），alpha = base_a * (1 - t)
for i in (1..=5).rev() {
    let t = i as f32 / 5.0;
    let alpha = base_a * (1.0 - t);       // t=1 时 alpha=0 跳过
    let r = max_r * t;
    div().absolute().left(px(cx-r)).top(px(cy-r)).size(px(r*2.))
        .rounded_full().bg(Hsla { h, s, l, a: alpha })
}
```
注意 `.children(vec)` 在内容之前调用即可垫底，父容器要 `.overflow_hidden()`。

### 3.12 布局速查
- 线性渐变直接当背景：`.bg(linear_gradient(160., linear_color_stop(rgb(TOP), 0.), linear_color_stop(rgb(BOTTOM), 1.)))`
- 行/列：`.flex()` + `.flex_col()`；等分：`.flex_1()`；间距：`.gap_2()`（8px）
- 内边距预设：`px_2()=8px / px_4()=16px`；计算器键区对齐 Win11 用 **8px 边距 + 8px 间距**
- 溢出省略：`.overflow_hidden()`；绝对定位：`.absolute().top(px(..)).left(px(..))`

## 4. 本机环境限制（务必遵守）

1. **本机无法构建 gpui**：GNU 工具链缺 windres/fxc（gpui build.rs 需要），MSYS 环境必挂 → **产物一律 GitHub Actions (windows-latest + MSVC) 构建**。
2. **Windhawk 注入导致本地 rustc 偶发崩溃** → 代码验证走 CI，本地只做文本级检查（括号平衡等）。
3. **git push/fetch 被代理掐断** → 一律 `gh api Contents API` 逐文件 PUT + base64 + md5 校验（sha 用 40 位十六进制正则判断是否存在，404 时 gh 会吐错误 JSON 污染变量）。
4. **验收勿抢前台**：截图会截到用户正在用的窗口；启动验证用 `Start-Process -PassThru` + 12s 后查 `HasExited` + 读 WorkingSet 即可，视觉让用户自己看。

## 5. CI 流程（.github/workflows/build.yml）

- runner：`windows-latest`，`dtolnay/rust-toolchain@stable`（MSVC 默认工具链）
- push main → 出 artifact（workflow 内置改名 `计算器.exe` + `Compress-Archive` 打 `CalcGpui-win64.zip`）
- push `v*` tag → 创建 Release 并附 zip（**附件必须 ASCII 外名**，GitHub Release 不支持非 ASCII 文件名）
- 打 tag 用 API 两步：`POST /git/tags` → `POST /git/refs`；打前确认所有文件已推齐且 md5 校验通过

### 下载 artifact 的注意点
```
gh api repos/OWNER/REPO/actions/artifacts/<id>/zip > file.zip
```
- **不要**带 `-H "Accept: application/octet-stream"`（会 415）
- API 偶发瞬时 EOF/404，循环重试 3-5 次即可

## 6. 验收清单（每次改版走一遍）

1. 启动存活（12s 后未退出、标题正确）
2. exe/zip 体积记录（基准：5.84MB / 2.57MB）
3. 内存 WorkingSet（基准：~84MB）
4. 视觉：渐变底色、柔光斑衰减（无硬边）、按钮圆角、= 橙键、⌫ 字形
5. Release 版确认无控制台黑窗、任务栏/资源管理器图标正确

## 7. calc-gpui v0.1.0 功能对照（相对 egui 版）

已对齐：6 行键位（% CE C ⌫ / x² ∛x √x ÷ / 789× / 456− / 123+ / x^y 0 . =）、连等重复运算、CE/C 语义、百分比、一元即时运算、千位分组、长数字缩字号、错误态红色、历史记录（持久化 `%APPDATA%\calc-gpui\history.txt`，点击回填）。

**未做（后续可加）**：
- 物理键盘输入（egui 版有 Key+Text 双路径去重）
- 深色主题跟随系统
- 窗口图标（任务栏/exe 已有，运行时窗口图标由 titlebar 图标区承担，如需自绘可加载 ico）
- 历史面板拖宽（当前固定 190px 浮层）

## 8. 快速排错索引

| 症状 | 原因 | 解法 |
|---|---|---|
| E0432 `prelude` | 裸 `use prelude::*` | `use gpui::prelude::*` |
| E0308 expected Pixels | size() 裸数字 | 包 `px()` |
| E0433 WindowBounds | 漏导入 | 加进 use gpui::{...} |
| E0599 no method display | 字段当方法 | 直接访问字段 |
| 界面空白不显示 0 | derive(Default) 空串 | 手写 impl Default |
| 双击 exe 出黑窗 | console 子系统 | `#![windows_subsystem="windows"]` |
| 图标字形怪 | Fluent Icons PUA 回退 | Segoe UI Symbol + 标准 Unicode |
| 圆形光斑有硬边 | 单层平涂 | 5 层同心圆衰减 |
