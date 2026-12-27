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

### 任务栏开始按钮原生替换与无条件 Win 键接管
- **原生 Win11 XAML 开始按钮替换（`bicktop-tap`）**：直接注入 `explorer.exe` 的任务栏 XAML 可视树替换开始按钮图标，零顶层覆盖窗口，彻底消除点击任务栏/托盘/显示桌面时的闪烁；支持 Bicktop 直角 Logo、Win10 斜透视风、Win11 默认与无圆角纯白样式，以及跟随主题 / 自动单色 / 自定义颜色。
- **系统级 Win 键接管**：在 `explorer.exe` 进程内通过 `ApplicationManager_ImmersiveShellWindow` 的 `WH_GETMESSAGE` 钩子与 `Shell_TrayWnd` 的 `SC_TASKLIST` 子类化，即使焦点位于任务管理器等高权限窗口，按下 Win 键或 `Ctrl+Esc` 仍稳定呼出 Bicktop，不会弹出原生 Win11 开始菜单（`Ctrl+Shift+Esc` 保持不变）。

### 系统级搜索（Win10 风格双栏）
- **全局直达**：支持 `Win+S` / `Win+Q`、接管任务栏搜索按钮或聚焦开始菜单直接打字呼出，内嵌中文 IME 组合串渲染与四则表达式计算。
- **双栏结果与预览**：左侧提供最近搜索（相对时间戳与清除）、7 类筛选胶囊（全部 / 应用 / 文档 / Web / 设置 / 文件夹 / 照片）及分组结果（最佳匹配、应用、设置、文档、文件夹、照片、Web 搜索、Microsoft Store）；右侧展示大图标详情预览、路径/大小/修改时间、`打开` 按钮与 `选项 ▾` 上下文菜单（以管理员身份运行、打开文件位置、固定/取消固定到开始屏幕、固定到任务栏、应用设置、打分并评价、共享、复制路径、卸载）。
- **低优先级两阶段索引**：后台 `THREAD_PRIORITY_BELOW_NORMAL` 异步索引 `FOLDERID_AppsFolder`、开始菜单快捷方式、最近文档与受限用户目录，并内置常用 Windows 设置与管理工具目录（支持中文、英文与拼音首字母匹配）。

### 自由网格与 Win10 磁贴交互
- **网格对齐 · 自由放置**：磁贴对齐 `48 DIP` 网格单元，可自由拖动到分组内任意空位并保留留空，不再强制挤回左上角；拖到单个磁贴边缘自动对调，支持 15 步 `Ctrl+Z` / `Ctrl+Y` 撤销重做，以及右键一键「整理磁贴（紧凑排列）」。
- **Alt + 拖拽自定义大小**：按住 `Alt` 拖动（或拖右下角）可自由调整磁贴尺寸，并实时显示半透明虚影框、网格参考线与 `列 × 行` 尺寸角标；右键菜单保留小 / 中 / 宽 / 大常用规格与操作提示。
- **磁贴文件夹**：将磁贴拖到另一磁贴中心 50% 区域合并为 Win10 风格磁贴文件夹，显示内部图标网格，点击同列向下展开抽屉。
- **入场动效与引导**：提供 **交错入场** 与 **简化入场** 两种磁贴动效模式并完整持久化；首次启动提供动画手势教程（空白区左键框选、Alt 调整大小、中键多选），后续可在设置中重开。
- **导入、同步与右键菜单**：右键「导入模式（防自动收起）」支持连续拖入文件；文件选择器支持批量多选；支持从当前用户开始菜单同步快捷方式，并可开关资源管理器右键「添加至 Bicktop」。

### 设置窗口、安装器与便携存储
- **清晰分类的设置窗口**：基本设置、主题、磁贴、动效、列表视图、任务栏托管、配置与同步、关于；内置跨页搜索、滑块内联数值编辑与双击/右键重置。
- **配置文件位置可切换**：支持 **AppData** 与 **程序当前目录便携模式** 一键切换并自动迁移 `settings.json`、`tiles.json`、`icons/` 与 `backgrounds/`。
- **单文件安装程序**：运行 `.\scripts\build-installer.ps1` 可打包内嵌发布版 `bicktop.exe` 与 `bicktop_tap.dll` 的 `dist/bicktop-setup.exe`，支持选择配置目录、资源管理器右键菜单及干净卸载。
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
