---
version: 1
slug: "settings"
primary_target: "desktop/src/settings/view.rs"
related_targets: ["desktop/src/settings/theme.rs", "desktop/src/settings/fields.rs", "desktop/src/settings/scroll.rs"]
---

# fishcreen 设置面板

页面依次显示「屏幕与模式」「硬件调光」「空闲熄屏」「常规」。默认窗口为 572 × 850 逻辑像素，高度随工作区缩小。最小窗口为 420 × 520。宽度小于 32 rem 时，滑块和数值框移到标签下方。

- 页头显示图标、名称、版本号、实时状态和「立即恢复」。常规亮度提示省略「目标屏幕」。
- 首行「生效屏幕」右侧的加号添加屏幕，后续行右侧的减号移除对应屏幕。每行显示分辨率和主副屏身份。
- 「硬件调光」标题右侧是全局开关。卡片依次显示鼠标离开后变暗、亮度恢复时间、亮度渐变和默认收起的「高级」。展开后显示亮度变暗时间、亮度变暗帧数、曲线指数、亮度恢复帧数和 DDC 响应提示。
- 只有中间内容区滚动。数值旁保留单位。
- 底栏固定显示保存状态、取消、应用和保存。保存失败时保留草稿和错误信息。

[视觉规范](../../DESIGN.md) · [模式与熄屏行为](../../PRODUCT.md)
