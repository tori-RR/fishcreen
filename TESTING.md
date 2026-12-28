# 构建和验证

Windows x64 使用 Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 和 Git。首次构建需要从 crates.io 和 GitHub 解析锁定的依赖。fishcreen 通过 GPUI Kit 的 `gpui-fast` feature 使用 GPUI-Fast 0.1.25 和 D3D11。升级时一起检查 `gpui-fast` 和所有 `gpui-fast-*` 包。只更新主包可能保留旧的 Windows 后端。

```powershell
.\check.ps1 -NoBuild
.\build.ps1 -Preview
cargo tree --manifest-path desktop/Cargo.toml --locked -e normal,features -i gpui-fast-windows
```

默认构建目录为仓库根目录的 `.build\`，整个目录由 Git 忽略。从仓库根目录或 `desktop\` 运行 Cargo 时，[项目配置](.cargo/config.toml)将编译缓存和原始产物放在 `.build\target\`。显式设置 `CARGO_TARGET_DIR` 可以覆盖此路径。

- `check.ps1` 运行 rustfmt、核心测试和 GPUI 界面测试。省略 `-NoBuild` 会将 Release 放在 `.build\validation\<时间戳>\` 下。
- 在配置好 MSVC 的 PowerShell 中运行 `build.ps1`，默认输出到 `.build\fishcreen.exe`。用 `-OutputDirectory` 指定安装目录。已有文件会保留带时间戳的备份，若目标正在运行会停止部署。用 `-NoDeploy` 跳过部署，`-Launch` 打开实际设置。
- `build.ps1 -Preview` 直接从构建目录打开独立预览。仅在显式指定 `-OutputDirectory` 时才会先部署到指定目录。
- `--preview` 使用内存中的示例设置，可和日常版同时打开。白名单选择器读取本机当前进程。预览不会启动托盘、读写开机项、加载亮度恢复记录或调用 DDC。关闭预览后修改丢弃。
- `--settings` 打开实际设置，`--paused` 暂停自动调光。后者仍使用正式配置和恢复流程。日常实例运行期间，单击托盘打开设置。
- `--diagnose` 将版本、配置、显示器和开机启动状态写入 `%LOCALAPPDATA%\fishcreen\diagnostics.json`。诊断只读设置，不触发迁移，导出时省略 `appWhitelist` 内的本地程序路径。

## 界面验收

在普通对比度的 Windows 交互桌面上，可单独运行 `cargo test --manifest-path desktop/Cargo.toml --locked popup_menu_tracks_theme_on_the_same_tray -- --ignored --nocapture`。测试创建临时托盘图标，依次打开深、浅、深三次原生菜单并采样背景色。弹出期间保持桌面可见。旧版 Windows、缺少对应 UxTheme 导出或开启高对比度时，菜单配色由系统决定。

切换明亮和黑暗主题，检查任务栏和通知区图标左侧小屏幕始终保持石墨灰。取消后应恢复已保存的主题。应用「跟随系统」并关闭设置，变更 Windows 应用模式后检查托盘是否随之更新。

检查默认和最小窗口的控件对齐、单区域滚动、固定操作栏、明暗主题和键盘焦点。输入数值、切换预设及开关，核对应用、保存、取消和失败后的草稿。关闭实际设置后，从托盘重开、切换模式并正常退出。

在独立预览中悬停版本号应提示「检查更新」，旁边的 GitHub 图标无气泡，点击仍打开项目主页。点击版本号后检查进度和防重复请求。核对结果与 [GitHub 最新正式版](https://github.com/tori-RR/fishcreen/releases/latest) 一致。检查「已是最新」和「发现版本 2.0.3」等提示，只有新版提供带 GitHub 图标的「查看」按钮。检查网络失败后能否重试、未应用的修改是否保留。常规测试使用合成发布数据，无需连接 GitHub。

更新提示从上方 96 逻辑像素处滑入并淡入，耗时 400 毫秒。停稳后在页头下方水平居中，滚动时位置固定。停留 3 秒后向上滑出并淡出，耗时 200 毫秒。悬停提示或按钮时保留，移开后重新计时 3 秒。开启减少动画后应跳过进出动画，保留计时和悬停行为。

检查鼠标卡顿时，分开验证 UIA 调用、鼠标输入和画面更新。打开预览，点击「亮度渐变」，确认「日常模式」切到「自定义」且渐变参数禁用。最小化还原后再次点击，确认参数可用。静置几秒再操作，检查是否需要调整窗口大小才刷新。取图可能影响重绘，可在截图前独立观察不受悬停影响的区域。

在实际副屏上分别检查四款熄屏样式。两款百叶窗都应从上到下闭合，第二款的右边缘随开合转动。中途移动鼠标应从当前位置反向展开。开启「显示活跃应用」后，确认前台窗口与副屏重叠的部分保持可见。

单独开启「显示白名单应用窗口」，刷新并搜索当前进程，添加一个有两个窗口的应用。应用设置后切到其他程序，确认两个窗口仍然可见，挡在前面的非名单窗口仍受黑幕覆盖。再开启活跃应用开关，确认前台窗口也可见。关闭白名单并保存后重开，确认名单保留。移除应用后确认其后台窗口恢复遮盖。

在独立预览中开启白名单，检查准星位于进程下拉框与刷新按钮之间。按住准星拖到另一块屏幕，确认设置窗口暂时让开、目标窗口出现高亮边框。松开后核对应用路径，再从下拉框选择同一应用，应只有一条记录。分别检查按 Esc、按右键、切换焦点、拖到桌面和任务栏，确认没有误添加或遗留边框。

关闭两个窗口开关，等副屏完全变黑后，用键盘切换前台窗口，或让置顶小组件出现在副屏。检查任务栏和应用窗口是否持续露出，确认黑幕恢复置顶时焦点仍在原应用。鼠标唤醒后，检查窗口是否恢复正常显示。

自动化测试 `idle_overlay_recovers_from_demotion_and_late_topmost_windows` 在桌面范围外启动真实黑幕，分别模拟取消置顶、其他屏幕的置顶小窗和移入黑幕的置顶小窗。测试期间没有新的动画帧，覆盖检查由黑幕线程独立执行。

## 多屏控制

在独立预览中切换四块屏幕，分别修改模式、开关和参数，确认切屏保留草稿。检查共享预设的重命名和连续删除，确认删除后列表仍展开。展开「高级」修改亮度恢复帧数，收起再展开检查数值。

使用真实设备时，先保留一块未启用的屏幕。跨屏移动鼠标，确认离屏延迟和返回恢复互相独立。比较各屏幕原亮度与停用、退出后的读数。断开其中一块屏幕，检查其他屏幕仍能工作，重新连接后核对设备身份和恢复值。

## Windows 窗口显示与帧唤醒

Windows 后端使用 crates.io 发布包。GPUI-Fast 在窗口恢复可见时重新调度延迟的帧请求，详见[上游修复](https://github.com/longbridge/gpui-fast/pull/268)。窗口已可见但点击后画面停滞时，按上面的「界面验收」复测重绘。

以 `-WindowStyle Hidden` 启动时，Windows 可能用 `STARTUPINFO` 的 `SW_HIDE` 覆盖首次 `ShowWindow`。`desktop/src/settings/mod.rs` 在预览或设置窗口打开后、从托盘再次激活已有窗口前检查 `IsWindowVisible`。只对仍隐藏的目标窗口调用一次 `ShowWindowAsync(SW_SHOW)`。最小化还原由 GPUI 处理。日常仅驻留托盘时正常启动并省略 `--settings`。

- 在 Windows 交互桌面运行 `.\scripts\test-hidden-start.ps1`，默认测试 `.build\target\release\fishcreen.exe`。用 `-Executable` 指定其他构建。脚本以 Hidden 启动独立预览，要求 10 秒内出现可响应的可见窗口，结束时关闭该预览。
- 验收托盘时使用独立测试环境，确保没有同名互斥锁的常驻实例。以 Hidden 启动且不传 `--settings`，确认只出现托盘图标。右键选择「设置」，确认窗口可见。分别在隐藏、最小化和关闭窗口后左键单击托盘，确认前两次恢复同一窗口，关闭后可重新创建窗口。

自动测试使用合成数据、临时目录和无头窗口。实际 DDC、亮度恢复、热插拔、睡眠唤醒、混合 DPI 与系统启动仍需在对应硬件和桌面环境验收。
