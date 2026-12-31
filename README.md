# 计算器（GPUI 版）

Lamina/Arke 风格的 Windows 计算器，使用 GPUI（D3D11 渲染 + DirectWrite 文字）构建。

## 特性

- 🎨 暖象牙白渐变 + 桃色环境光柔光斑（Arke/Lamina 审美）
- ⌨️ 6 行键位对齐 Win11 标准型：% CE C ⌫ / x² ∛x √x ÷ / 789× / 456− / 123+ / x^y 0 . =
- 📜 历史记录（点击回填结果，持久化到 %APPDATA%\calc-gpui\history.txt）
- 🔢 千位分组显示、长数字自动缩字号、错误态红色提示
- 🪶 体积 5.84MB / 内存 ~84MB（对比 egui 版 6.52MB / 371MB，内存降 77%）
- 🔇 Release 版无控制台黑窗，exe 内嵌图标与版本信息

## 技术栈

- gpui 0.3.0 + gpui_platform 0.3.0（Windows 后端 = gpui_renderer_d3d11）
- Rust stable（edition 2024），仅支持 CI 构建（windows-latest + MSVC）

## 构建

推送到 main 自动构建 artifact；推送 `v*` tag 自动发布 Release。

## 许可证

Apache-2.0
