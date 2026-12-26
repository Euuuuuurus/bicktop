# Bicktop V3 规格

本文件是当前仓库的权威规格。历史终端版本保存在 `archive/terminal-era` 分支和 `archive/with-terminal-v1` 标签中。

## 1. 工程约束

- 不 push、不 `reset --hard`、不改写历史；提交不得包含 `.codex-*`。
- `bicktop-core` 保持 `#![forbid(unsafe_code)]`。
- `crates/bicktop/src` 任一 `.rs` 文件不超过 800 行。
- 废弃代码直接删除，不用 `#[allow(dead_code)]` 保留。
- 自动验收固定 `BICKTOP_POWER_DRYRUN=1`、`BICKTOP_OPEN_DRYRUN=1`，隔离 `LOCALAPPDATA` 与注册表启动项键。
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo build --workspace --release` 必须全部通过。

## 2. 纯磁贴双模式

`RunMode` 只包含 `Desktop`（默认）和 `Start`。旧字符串 `desktop-terminal` 读取时映射到 `Desktop`。两种模式共享 48 DIP 侧栏、磁贴画布、分组列表、单层文件夹磁贴、右键菜单、搜索、电源和独立 `Bicktop.Settings` 窗口。

### Desktop

- 挂在 `SHELLDLL_DefView` 子窗口，经典桌面回退到 `WorkerW`。
- 磁贴与列表项单击只选中，双击或 Enter 打开；搜索结果保持单击/Enter 打开。
- 背景固定不透明自定义背景。
- 启动时无系统背景回退 Toast；失败只写入不含用户路径的本地日志。

### Start

- 启动时预创建隐藏、置顶、不占任务栏、无 GDI 重定向的窗口。
- 全屏或至少 640×480 DIP 的部分屏；锚点为左下或底部居中。
- 呼出时打开搜索并让搜索框获得焦点；单击画布磁贴可穿透关闭搜索并直接打开。
- 磁贴、列表项、搜索结果单击即打开，打开成功后自动收起。
- 失焦、Esc、再次单按 Win 收起。Win 低层钩子在独立线程安装，组合键透传；钩子模式可用时，备用热键被其他进程占用只记录日志，不阻止 Win 呼出。
- 呼出动画支持滑入、淡入、缩放、无四种；进入 200 ms、退出 150 ms，可从当前可见进度反向打断。

## 3. 背景与设置

设置窗口只有五页：常规、外观与背景、磁贴、列表视图、关于。旧配置中的终端与分屏字段被忽略，schema 为 3。

- 桌面自定义：纯色默认 `#14181F`；图片可复制到 `%LOCALAPPDATA%\\Bicktop\\backgrounds\\`；支持填充、适应、拉伸、居中、平铺。压暗 0%–80%，默认 35%。
- 开始自定义：面板圆角 0–24 DIP，默认 12 DIP，全屏为 0；二级项为纯色或自定义图片、填充和压暗。
- 开始亚克力：圆角 0–32 DIP，全屏为 0；透明度 10%–90%，默认 40%；底色叠加不透明度为 `1 - transparency`；模糊 0–64 DIP，默认 20 DIP。
- 开始液态玻璃：圆角固定 16 DIP；色调浓度 0%–60%，默认 18%；折射 0.5×–1.5×，默认 1.0×。不显示圆角或模糊滑块。

设置组合变化时只暴露当前适用的二级控件。所有数值在 Core 反序列化、保存和运行时再次夹紧。

## 4. 透明合成与液态玻璃

开始窗口使用 `WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP`，调用 DWM 关闭系统默认圆角，并经 `Presenter` 的预乘 DirectComposition 交换链呈现。最终完整 UI 按窗口物理尺寸应用一次圆角 SDF：轮廓外 `[0,0,0,0]`，边界 1.5 px 按覆盖率预乘抗锯齿。

液态玻璃为原生 D3D11 `vs_5_0`/`ps_5_0` 全屏三角形 Pass，输入 1:1 物理分辨率清晰图与约 8 DIP 模糊图：

1. 圆角半径 `R = 16 * scale`，倒角环宽 `1.6R`，边缘系数 `u = saturate(1 + d/(1.6R))`。
2. 3D 法线：`sin_t = u^1.5`、`cos_t = sqrt(max(1 - sin_t², 0.04))`、`N = normalize(float3(g*sin_t, cos_t))`。
3. Snell 三通道色散：基准 `eta_G=1/1.52`，R `×1.045`、B `×0.955`，位移 `(T.xy/max(-T.z,0.15)) * 1.8R*strength`。
4. 边缘在模糊与清晰纹理间过渡，叠 `1.15` 倍局部饱和度与 `+6%` 焦散，再叠 Schlick Fresnel、双镜面高光、1.2 px 细描边及最终玻璃色调。
5. GPU 失败时记录日志并切到确定性 CPU 参考实现；不是静默退化为亚克力。

## 5. 其他交互

- 状态 Toast 只用于用户操作错误，3.5 秒后淡出、3.8 秒清空。壁纸、屏幕捕获、呈现和桌面宿主故障只记日志。
- 快捷方式和应用图标从 `SHIL_JUMBO` 取完整图标，`ILD_TRANSPARENT` 保留 alpha；无 alpha 时从 `GetIconInfo` 掩码恢复透明。256×256 缩到 64×64 不得只取左上四分之一或产生黑底。
- 搜索面板左边固定为侧栏右缘 48 DIP；“最佳匹配”徽章宽 116 DIP。
- 仓库与发布产物不含终端内核、伪终端、分屏树、旧 DLL 或其构建脚本。

## 6. 验收

`scripts/check-V3.ps1` 是唯一总门禁，覆盖静态残留与 800 行检查、fmt/clippy/test/release、真实进程交互、Win 释放后首帧时延、开关各至少五个中间帧、单击/双击语义、自动收起、尺寸拖拽持久化、图标透明、液态玻璃 D3D11 输出、设置页组合、视觉证据和发布包内容。视觉证据位于 `artifacts/v3/`，逐张检查结果记录在 `artifacts/v3/REVIEW.md`。
