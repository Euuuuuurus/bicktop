<p align="center">
  <img src="crates/bicktop/assets/bicktop-logo.png" width="96" height="96" alt="Bicktop Logo" />
</p>

<h1 align="center">Bicktop</h1>

<p align="center">
  原生 Rust + Windows API（Direct2D / DXGI / Windows.UI.Composition）编写的 Win10/11 风格磁贴开始菜单与桌面应用。
</p>

<p align="center">
  无第三方运行时依赖 · 单可执行文件即开即用 · 透明直角 Logo 与系统托盘 · 实时亚克力与液态玻璃
</p>

---

## 核心特性

### 两种运行模式
- **开始菜单模式（`start`，无配置文件时默认）**：预创建隐藏的置顶弹出窗口，默认启用 **实时亚克力毛玻璃**、圆角窗口（`960×640 DIP`）、边缘阴影与 **Win 键呼出**；支持自定义全局热键、左下角热角与系统托盘单击呼出，磁贴/列表/搜索结果单击即打开并自动收起。
- **替换桌面模式（`desktop`）**：挂载到 Explorer 桌面宿主，常驻桌面；单击选中、双击或 `Enter` 打开，背景固定为不透明自定义背景（纯色 / 图片 / 同步桌面壁纸）。

### 背景材质与流畅动画
- **亚克力（默认）**：基于 Windows Composition 实时模糊下方界面，支持 `0–100%` 透明度、`0–64 DIP` 模糊强度、`0–32 DIP` 面板圆角与窗口边缘阴影。
- **液态玻璃**：基于物理 SDF 凸面透镜位移图与实时合成，呈现边缘折射与高光层次；支持色调浓度、色调颜色与折射强度调节。
- **自定义背景**：纯色 `#14181F`、自选图片或系统桌面壁纸。
- **GPU 驱动开合动效**：支持滑入 / 淡入 / 缩放 / 弹性四种曲线；开合动画通过 Composition 根容器驱动，并配合高精度定时器、圆角快路径与 Direct2D 资源缓存减少卡顿。

### 自由网格与 Win10 磁贴交互
- **网格对齐 · 自由放置**：磁贴对齐 `48 DIP` 网格单元，可自由拖动到分组内任意空位并保留留空，不再强制挤回左上角；拖到单个磁贴边缘自动对调，支持 15 步 `Ctrl+Z` / `Ctrl+Y` 撤销重做，以及右键一键「整理磁贴（紧凑排列）」。
- **Alt + 拖拽自定义大小**：按住 `Alt` 拖动（或拖右下角）可自由调整磁贴尺寸，并实时显示半透明虚影框、网格参考线与 `列 × 行` 尺寸角标；右键菜单保留小 / 中 / 宽 / 大常用规格与操作提示。
- **磁贴文件夹**：将磁贴拖到另一磁贴中心 50% 区域合并为 Win10 风格磁贴文件夹，显示内部图标网格，点击同列向下展开抽屉。
- **原生中文 IME 搜索与表达式计算**：搜索栏随开始菜单材质同步，内嵌中文输入法候选与组合串渲染（无左上角系统弹窗），并支持直接输入四则运算表达式（`Enter` 复制结果）。
- **导入与同步**：右键「导入模式（防自动收起）」支持连续拖入文件；文件选择器支持批量多选；设置内提供 **「从当前用户开始菜单同步」**，递归收集 `%APPDATA%\Microsoft\Windows\Start Menu` 中的 `.lnk` / `.url` 快捷方式并去重。

### 设置窗口与便携存储
- **6 页设置窗口**：模式与呼出、背景与材质、磁贴与布局、动效与反馈、列表与数据、关于；内置跨页搜索、滑块内联数值编辑与双击/右键重置。
- **配置文件位置可切换**：支持 **AppData** 与 **程序当前目录便携模式** 一键切换并自动迁移 `settings.json`、`tiles.json`、`icons/` 与 `backgrounds/`。
- **系统托盘与直角图标**：启动自动挂载透明直角系统托盘图标（随深/浅色任务栏自动切换颜色，Explorer 重启后自动恢复），左键呼出菜单或打开设置，右键提供模式切换、设置、打开配置目录与退出；多尺寸透明 `.ico` 已内嵌至 `bicktop.exe`。

---

## 环境与构建

要求 Windows 10/11 x86_64 以及支持 Rust edition 2024 的工具链（内嵌图标资源需要 Windows SDK 的 `rc.exe`，缺失时自动跳过并保持正常构建）。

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
cargo run -p bicktop -- --windowed --mode desktop
```

常用维护脚本：

```powershell
# 重新生成直角透明 Logo 与多尺寸 ICO（crates/bicktop/assets）
cargo run -p bicktop -- --dump-logo crates/bicktop/assets

# 打包发布目录与 ZIP
pwsh -File .\scripts\package-release.ps1
```

## 许可

请参阅 [LICENSE](LICENSE) 与 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
