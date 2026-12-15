---
name: fishcreen
description: Windows 副屏亮度与黑幕控制工具的设置界面。
colors:
  dark-bg: "#101010"
  dark-panel: "#1c1c1c"
  dark-text: "#ededed"
  dark-muted: "#a6a6a6"
  dark-line: "#303030"
  dark-input: "#282828"
  dark-hover: "#333333"
  dark-accent: "#e5e5e5"
  dark-on-accent: "#171717"
  dark-accent-soft: "#2a2a2a"
  dark-track: "#555555"
  dark-thumb: "#f5f5f5"
  dark-success: "#92c8a6"
  dark-danger: "#ffb3b7"
  light-bg: "#f7f7f7"
  light-panel: "#fff"
  light-text: "#222222"
  light-muted: "#636363"
  light-line: "#e5e5e5"
  light-input: "#ededed"
  light-hover: "#e3e3e3"
  light-accent: "#2b2b2b"
  light-on-accent: "#fff"
  light-accent-soft: "#e9e9e9"
  light-track: "#8a8a8a"
  light-thumb: "#fff"
  light-success: "#347851"
  light-danger: "#a72e35"
typography:
  headline:
    fontFamily: "'Segoe UI Variable', 'Segoe UI', 'Microsoft YaHei UI', sans-serif"
    fontSize: "27px"
    fontWeight: 650
    lineHeight: 1.5
    letterSpacing: "-0.025em"
  title:
    fontFamily: "'Segoe UI Variable', 'Segoe UI', 'Microsoft YaHei UI', sans-serif"
    fontSize: "13px"
    fontWeight: 650
    lineHeight: 1.5
    letterSpacing: "0.015em"
  body:
    fontFamily: "'Segoe UI Variable', 'Segoe UI', 'Microsoft YaHei UI', sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.5
  field-label:
    fontFamily: "'Segoe UI Variable', 'Segoe UI', 'Microsoft YaHei UI', sans-serif"
    fontSize: "14px"
    fontWeight: 500
    lineHeight: 1.5
  label:
    fontFamily: "'Segoe UI Variable', 'Segoe UI', 'Microsoft YaHei UI', sans-serif"
    fontSize: "12px"
    fontWeight: 600
    lineHeight: 1.5
  caption:
    fontFamily: "'Segoe UI Variable', 'Segoe UI', 'Microsoft YaHei UI', sans-serif"
    fontSize: "11.5px"
    fontWeight: 400
    lineHeight: 1.6
rounded:
  number: "6px"
  select: "7px"
  button: "8px"
  message: "10px"
  switch: "12px"
  section: "14px"
spacing:
  detail: "3px"
  button-block: "7px"
  compact: "9px"
  control-gap: "12px"
  row-block: "17px"
  row-inline: "21px"
  section-gap: "27px"
  page-inline: "36px"
components:
  button-primary:
    backgroundColor: "{colors.dark-accent}"
    textColor: "{colors.dark-on-accent}"
    typography: "{typography.label}"
    rounded: "{rounded.button}"
    padding: "7px 17px"
  button-secondary:
    backgroundColor: "{colors.dark-input}"
    textColor: "{colors.dark-text}"
    typography: "{typography.label}"
    rounded: "{rounded.button}"
    padding: "7px 17px"
  button-secondary-hover:
    backgroundColor: "{colors.dark-hover}"
  button-text:
    backgroundColor: "transparent"
    textColor: "{colors.dark-accent}"
    typography: "{typography.label}"
    rounded: "{rounded.button}"
    padding: "7px 10px"
  button-text-hover:
    backgroundColor: "{colors.dark-accent-soft}"
  select:
    backgroundColor: "{colors.dark-input}"
    textColor: "{colors.dark-text}"
    rounded: "{rounded.select}"
    padding: "8px 10px"
    width: "217px"
  number-input:
    backgroundColor: "transparent"
    textColor: "{colors.dark-text}"
    rounded: "{rounded.number}"
    padding: "6px 3px"
    width: "48px"
  section-panel:
    backgroundColor: "{colors.dark-panel}"
    rounded: "{rounded.section}"
  switch:
    backgroundColor: "{colors.dark-track}"
    rounded: "{rounded.switch}"
    width: "38px"
    height: "22px"
  switch-checked:
    backgroundColor: "{colors.dark-accent}"
---

# Design System: fishcreen

## Overview

**Creative North Star: "安静的副屏调节台"**

界面的表达来自 Codex 参考截图的黑灰层级：中性背景承托低对比度分组，明暗反差标识可操作和已选状态，信息沿设置行依次展开。蓝色只保留在应用图标中，绿色和红色分别表达运行与错误状态。它是一个 Windows 操作面板，不是展示页；屏幕、模式、参数和保存状态比装饰更重要。

默认外观为黑暗，同时保留明亮与跟随系统。两套主题共享组件尺寸、字阶与交互结构，只替换语义色。系统字体、原生下拉选择和明确的键盘焦点保留桌面工具的熟悉感。

**Key Characteristics:**

- 黑灰中性面与明暗反差交互。
- 低起伏分组、精确设置行、连续阅读顺序。
- 滑块与可键入数值配对，单位紧邻数值。
- 状态与操作分层，修改不打断当前任务。

## Colors

GPUI Kit 的主题映射在 `desktop/src/settings/theme.rs` 中。以下是界面采用的明暗配色基准。

### Primary

- **中性交互色**（`dark-accent` / `light-accent`）：主按钮、选中滑轨、开启开关、恢复操作及焦点轮廓，以明暗反差建立层级。
- **交互底反差色**（`dark-on-accent` / `light-on-accent`）：用于交互色实底上的文字与开启开关的拇指。
- **柔灰提示底**（`dark-accent-soft` / `light-accent-soft`）：恢复按钮悬停及界面预览提示。

### Neutral

- **窗口底色**（`*-bg`）：设置页底层与固定操作栏。
- **分组面色**（`*-panel`）：参数分组与错误提示容器。
- **正文与次级文字**（`*-text` / `*-muted`）：分别承载字段内容及说明、分组标题、状态和单位。
- **细分隔线**（`*-line`）：只分隔同组设置行与底部操作区，不为每个字段增加边框。
- **控件底与悬停底**（`*-input` / `*-hover`）：下拉框、次按钮及数字输入的交互反馈。
- **未选滑轨与滑块**（`*-track` / `*-thumb`）：滑块和开关共用的中性控制色。
- **状态绿与错误色**（`*-success` / `*-danger`）：运行状态点及错误文字，不能取代可读文本。

**The One Accent Rule.** 操作层级使用黑灰明暗反差；蓝色仅留在应用图标中，绿色和红色仅表达状态，不用于普通设置分组的装饰。

## Typography

**Display Font / Body Font:** Segoe UI Variable → Segoe UI → Microsoft YaHei UI → sans-serif。没有额外网络字体。

**Character:** 界面以系统无衬线字体现出桌面工具的清晰与熟悉感；层级主要通过字号、字重和留白建立，不靠大面积高饱和颜色。

### Hierarchy

- **Headline**（`headline`）：应用名称使用 1.5 rem。
- **Title**（`title`）：分组标题，使用次级文字色，与线性图标并排。
- **Body / Field label**（`body` / `field-label`）：设置名称和基础内容；字段标签使用中等字重。
- **Label**（`label`）：按钮文字；下拉框和数字输入也采用小号控件字，但不强制共用按钮字重。
- **Caption**（`caption`）：版本、状态、屏幕信息、DDC 提示和单位使用 0.75 rem。

**The Numeric Pair Rule.** 滑块旁保留可编辑的数字框，单位独立显示。

## Layout

当前设置页采用单列纵向分组。窗口根布局由头部、可滚动内容、底部操作栏三行组成；只有内容区滚动。具体分组顺序与首屏策略记录在 `.impeccable/surfaces/settings.md`，不把该页面策略推广为所有未来界面的限制。

运行状态位于页头应用名称下方，常规亮度状态省略「目标屏幕」，例如「已调至最低亮度」。版本仅显示数字版本号。常驻说明只保留生效屏幕的分辨率与主副屏信息，以及亮度分组下的 DDC 提示。断连、恢复确认和保存反馈按实际状态显示。

常规窗口两侧各留 1.5 rem。分组间距为 1.5 rem，行内左右留白为 1 rem，数值框和滑块保持对齐。

默认窗口为 572 × 850 逻辑像素，高度随工作区缩小。最小为 420 × 520。宽度小于 32 rem 时，滑杆移到标签下方。

## Elevation & Depth

深度以窗口底、分组面和控件底的色调差异建立。静态分组没有阴影；细线只承担组内分隔。浮层的阴影由 GPUI Kit 提供。

## Shapes

分组使用舒缓的圆角（`rounded.section`），按钮和输入框采用更紧的圆角，避免所有控件共享一个夸大的轮廓。开关是水平胶囊，滑块拇指与状态点为圆形。线性图标保持统一描边，不以图标替代标签。

应用图标采用 `assets/fishcreen.svg` 矢量源，以暗色竖屏与蓝色亮屏组成独立标识；Windows PNG / ICO 从同一 SVG 导出。页头保留 44 × 44 的图标区域。

## Components

### Buttons

保存是底栏的主操作。

- **Primary:** 中性交互实底与反差文字，用于保存。
- **Secondary:** 中性控件底，用于取消和应用，悬停改用悬停底色。
- **Text:** 中性交互文字与可选线性图标，用于立即恢复；悬停显示柔灰底。
- **Hover / Focus:** 沿用 GPUI Kit 的悬停与焦点反馈。
- **Disabled:** 禁用时减弱对比。保存与应用在提交期间禁用；未修改时应用禁用。

### Cards / Containers

相近的参数放在同一分组内。

- **Shape / Background:** 分组圆角与分组面色，裁切子内容，静态无阴影。
- **Rows:** 设置名称与右侧控件垂直居中，最小行高 3.5 rem。相邻行之间使用一条分隔线。
- **Notes:** 与对应分组紧邻，不将 DDC 响应限制包装成性能承诺。

### Inputs / Fields

原生语义优先，既能拖动也能精确键入。

- **Select:** 原生下拉选择，控件底色、正文色、适度圆角；屏幕与模式的值允许省略显示，完整来源仍保留在选项中。
- **Slider + number:** 中性交互色已选轨道、中性未选轨道。数字右对齐，单位独立可读。范围与步长来自字段定义。
- **Switch:** 使用 GPUI Kit Switch，提供可访问名称与键盘操作。
- **Disabled:** 相关行降低不透明度，同时禁用滑块和数字输入，保留标签与单位。
- **Focus:** 控件由键盘聚焦时显示焦点轮廓。

### Status / Feedback

“显示活跃窗口”是独立于预设的全局黑幕偏好，默认关闭（完全覆盖）。开启后仅在前台窗口与所选屏幕相交处保留窗口画面；不改变硬件亮度策略。切换日常、观影或自定义模式时保留该开关，应用后持久保存。

页头显示运行状态，底栏显示保存结果和错误原因。预览明确标示示例数据。

### Application Mark

图标与名称横向排列，保留控件的独立文字标签。

### Motion

只为控件状态变化提供短过渡，不增加页面入场或滚动演出。控件动画遵从 GPUI Kit 的动态效果设置。

## Do's and Don'ts

### Do:

- **Do** 保留黑暗默认主题及明亮、跟随系统选项，使用语义色成对维护主题。
- **Do** 让字段名称、控件、数值和单位形成完整的可读操作组。
- **Do** 保留真实标签、键盘焦点、禁用语义和减少动态效果支持。
- **Do** 在只读预览、未连接屏幕、未应用修改和提交失败时准确呈现当前状态。

### Don't:

- **Don't** 将图标中的蓝色扩散到界面控件，或将绿色和错误色用作无语义装饰。
- **Don't** 为静态参数分组加入玻璃、渐变装饰或大面积阴影。
- **Don't** 隐藏精确数字输入，或把单位只放进不可见提示中。
- **Don't** 把配置时长描述为硬件保证，也不要把预览误称为真实设备验证。
