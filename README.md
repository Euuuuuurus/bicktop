# Bicktop V3

Bicktop 是使用 Rust 与微软官方 `windows` crate 编写的原生 Windows 磁贴应用。V3 移除了终端、伪终端、分屏、标签和工作区代码，只保留两种磁贴运行模式。

## 两种模式

- `desktop`（默认）：挂载到 Explorer 桌面宿主，使用 48 DIP 左侧栏、磁贴/列表画布和单层文件夹磁贴。单击选中、双击或 Enter 打开，背景固定为不透明自定义背景。
- `start`：预创建隐藏的置顶窗口，可由单按 Win 或备用热键呼出。磁贴、列表项和搜索结果单击即打开并自动收起；支持全屏或至少 640×480 DIP 的可拖拽部分屏窗口。背景为自定义、亚克力或液态玻璃。

设置窗口固定为五页：常规、外观与背景、磁贴、列表视图、关于。桌面模式不暴露透明参数；开始模式按材质只显示适用的圆角、透明度、模糊、色调和折射选项。

## 背景与合成

- 桌面自定义背景：纯色 `#14181F`、自选图片或同步桌面壁纸，压暗度 0%–80%，默认 35%。
- 亚克力：圆角 0–32 DIP、透明度 10%–90%、亚克力底色和 0–64 DIP 模糊；全屏时圆角为 0。
- 液态玻璃：固定 16 DIP 圆角、色调浓度 0%–60%、色调颜色和 0.5×–1.5× 折射强度；初始模糊约 8 DIP。正式路径是 1:1 物理像素 D3D11 全屏三角形像素着色器，CPU 实现仅作可诊断回退。

开始窗口采用 `WS_EX_NOREDIRECTIONBITMAP`、关闭系统默认圆角，并经 DirectComposition 预乘透明交换链呈现。完整 UI 在最终帧统一应用窗口级圆角蒙版，因此 48 DIP 侧栏不会在左上或左下重新填回透明角像素。

## 环境与构建

要求 Windows 10/11 x86_64 和支持 edition 2024 的 Rust 工具链。发布运行时不依赖额外原生 DLL。

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

开发运行：

```powershell
cargo run -p bicktop -- --windowed
cargo run -p bicktop -- --windowed --mode start
```

## 完整门禁

```powershell
pwsh -NoProfile -File .\scripts\check-V3.ps1
```

门禁固定 `BICKTOP_POWER_DRYRUN=1` 与 `BICKTOP_OPEN_DRYRUN=1`，使用临时 `LOCALAPPDATA` 和隔离注册表键。它依次执行静态清理检查、800 行红线、fmt、clippy、全量测试、release 构建、真实进程桌面/开始模式交互、动画连续帧、尺寸持久化、12 张 PNG 证据、打包与产物校验。日志在 `artifacts/v3/logs/`。

液态玻璃着色器可由 Windows SDK `fxc.exe` 重建：

```powershell
pwsh -File .\scripts\build-liquid-glass-shader.ps1
```

## 打包

```powershell
pwsh -File .\scripts\package-release.ps1
```

`dist/bicktop-<version>-win-x64/` 与同名 ZIP 只包含可执行文件、README、架构说明、第三方声明、校验和；不包含任何已移除的终端运行时。打包脚本会在发布目录中运行一次离屏 PNG 自检。
