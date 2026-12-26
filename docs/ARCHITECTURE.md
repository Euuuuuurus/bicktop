# Bicktop V3 架构

## 工作区

```text
bicktop-core（#![forbid(unsafe_code)]）
  ├─ background  背景枚举、坐标、压暗与对比度纯计算
  ├─ run_mode    Desktop / Start、窗口尺寸、锚点、热键、动画
  ├─ settings    schema 3、严格修复、原子持久化
  ├─ tile_board  磁贴模型、确定性装箱、桌面合并
  ├─ tile_ui     选择、拖拽、命中、尺寸切换
  ├─ list_view   分组列表排序与几何
  ├─ folder_list 单层目录快照
  └─ layout      通用 Rect，仅此一个布局几何类型

bicktop
  ├─ app/          App 状态、交互、动画、Toast、缓存与持久化
  ├─ window/       Win32 消息过程、启动、运行模式切换、窗口/桌面呈现
  ├─ start_mode   备用热键与独立线程 Win 低层钩子及安全卸载
  ├─ presenter     DirectComposition 预乘交换链；开始模式固定透明路径
  ├─ desktop       SHELLDLL_DefView / WorkerW 宿主发现与维护
  ├─ render/       Direct2D UI、PNG 合成、最终窗口级圆角蒙版
  ├─ gfx/
  │   ├─ wallpaper       WIC 来源、Direct2D 模糊与亮度
  │   ├─ liquid_glass    CPU 回退与光学常量
  │   ├─ liquid_glass_d3d11 原生全屏三角形 GPU Pass
  │   ├─ icons           Shell 图标线程池、透明与掩码恢复
  │   └─ offscreen       WIC PNG 编码
  ├─ ui/settings_window/ 独立窗口、五页布局、绘制、原生输入和取色器
  └─ logging       有界、无路径/内容的诊断事件
```

## 数据流

1. `settings.json` 与 `tiles.json` 在应用层原子加载；字段级错误隔离，未知旧字段忽略。
2. 主窗口计算模式专用几何，App 更新选择、搜索、列表、拖拽与动画状态。
3. `render` 把 App/离屏场景收敛成 `RenderModel`，Direct2D 绘制一帧预乘 BGRA。
4. 开始模式的完整 UI 在最终帧统一应用圆角覆盖率；这覆盖侧栏、画布、弹出层和动画层。
5. Desktop 把完整帧送到 Explorer 桌面宿主；Start 把完整帧送到预乘透明的交换链。Acrylic/Liquid 模式的交换链挂在 Windows Composition 根视觉中，位于实时 Host Backdrop 之上。

## 开始窗口背景

`WallpaperCache` 只服务 Desktop 与 Start Custom。Desktop 强制不透明自定义效果；Start 的 Custom 图在应用前透明合成。Start Acrylic/Liquid 会清空该缓存，不读取 Custom 图片，也不抓取屏幕。应用帧只绘制透明染色、材质高光与控件。

Acrylic/Liquid 的实时背景由 Windows Composition `HostBackdropBrush` 产生，应用再通过 `IGraphicsEffectD2D1Interop` 的 Direct2D Gaussian 描述把模糊强度交给合成器。模糊变化会重建轻量效果画刷，不复制背景像素。Windows 11 使用 `DWMWA_USE_HOSTBACKDROPBRUSH`；Windows 10 使用 `WCA_ACCENT_POLICY` 丙烯模糊作为宿主输入。背景 Sprite 与内容一起应用滑入、淡出和缩放变换，因此窗口移动时没有静止矩形或拖影。

旧的全屏液态玻璃 GPU/CPU Pass 仍可用于确定性的离屏图像与回归测试，但不再为 Start 生成模拟桌面背景。实时背景只有一个来源：窗口下方的桌面和窗口。

## 输入与动画

Desktop 画布单击选中，双击和 Enter 打开；Start 在抬起鼠标时直接打开，成功后设置自动收起请求。开始模式呼出搜索面板时，点击真实画布目标会在 Start 中关闭面板并继续完成该次点击。

`begin_animation` 重置原始时钟并保存当前可见进度。反向打断将可见进度换算为新时间线的起点；滑入、淡入、缩放、无最后都在同一 Direct2D 帧上应用，因此中间帧和关闭过程可连续采样。Toast 是唯一会进入 UI 的临时状态文本。

## 图标与设置

Jumbo Shell 图像列表以 `ILD_TRANSPARENT` 返回完整图标，再由 GDI 绘制/缩放；透明通道全零时读取 `ICONINFO.hbmMask` 恢复透明。最终上传前只做一次预乘转换。

设置窗口五页共享同一布局求解器。外观页按模式与效果动态生成控件；液态玻璃固定 16 DIP 圆角，因此没有圆角滑块。布局在六种窗口尺寸与 DPI 下验证不重叠。
