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
  dark-accent: "#e5e5e5"
  dark-focus: "#9ac7ff"
  dark-success: "#92c8a6"
  dark-danger: "#ffb3b7"
  light-bg: "#f7f7f7"
  light-panel: "#ffffff"
  light-text: "#222222"
  light-muted: "#636363"
  light-line: "#e5e5e5"
  light-input: "#ededed"
  light-accent: "#2b2b2b"
  light-focus: "#2864aa"
  light-success: "#347851"
  light-danger: "#a72e35"
rounded:
  control: "8px"
  section: "14px"
---

# fishcreen 设置界面

[页面布局与分组](.impeccable/surfaces/settings.md) · [主题实现](desktop/src/settings/theme.rs) · [图标资源](assets/icon-source.md)

## 视觉层级

默认深色，支持浅色与跟随系统。两种主题共用布局和组件尺寸。用灰阶区分窗口、分组和控件，组内使用细分隔线。保存按钮、选中滑轨和开启的开关以明暗反差突出。

键盘焦点使用蓝色轮廓。绿色表示运行正常，红色用于错误。图标左侧竖屏在两种主题中都保持石墨灰，右侧横屏保持蓝色。

## 控件与交互

- 使用系统字体。应用名为 1.5 rem，分组标题配线性图标，版本、状态与单位为 0.75 rem。
- 分组间距与常规窗口两侧留白均为 1.5 rem。每行最小高度为 3.5 rem，左右留白为 1 rem。
- GPUI Kit 下拉框右侧对齐。滑块与可编辑数字框成对出现，数值右对齐，单位独立显示。[字段定义](desktop/src/settings/fields.rs)控制范围、步长和可用状态。
- 保留可访问名称和键盘操作。禁用参数时同时禁用滑块与输入框。
- [滚动逻辑](desktop/src/settings/scroll.rs)为滚轮提供平滑过渡，保留精确输入并尊重系统减少动画设置。
- 应用后窗口保持打开，保存后关闭。取消时恢复已保存的主题，断连与亮度恢复确认按实际状态显示。
