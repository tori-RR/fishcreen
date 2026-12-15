# fishcreen 图标

[fishcreen.svg](fishcreen.svg) 是图标源文件。左侧竖屏保持熄灭的石墨灰，右侧横屏使用蓝色渐变。深色主题只调整边框对比度。

| 资源 | 用途 |
| --- | --- |
| [fishcreen.ico](fishcreen.ico) | EXE 默认图标，浅色主题的窗口与托盘图标，资源 ID 1 |
| [fishcreen-dark.ico](fishcreen-dark.ico) | 深色主题的窗口与托盘图标，资源 ID 2 |
| [fishcreen.png](fishcreen.png) | 设置页头，512 × 512 透明 PNG |
| [readme-header.svg](readme-header.svg) | README 单独使用的图标与字标组合 |

在配置好 MSVC 的 PowerShell 中运行 `.\scripts\build-icons.ps1`。脚本调用 [Rust 生成器](../desktop/examples/icons.rs)，输出 PNG 和两组包含 16、24、32、48、64、256 像素图像的 ICO。可用 `-OutputDirectory` 指定独立目录做对比。

[Windows 资源表](../desktop/fishcreen.rc)绑定两个图标 ID。运行 `.\check.ps1 -NoBuild` 检查两种主题下各尺寸的左屏颜色。
