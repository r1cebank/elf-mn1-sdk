# elf-mn1-sdk

[English](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.md) · [日本語](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.ja.md) · [简体中文](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.zh-CN.md)

使用 Rust、Godot 或自己的渲染器，为索尼 ELF-MN1 空间现实显示屏开发裸眼 3D 应用。SDK 通过 USB 读取设备的出厂校准数据并跟踪双眼位置，将左右眼画面合成为一路 DisplayPort 视频输出。无需 Unity 或索尼运行时。

[API 文档](https://docs.rs/elf-mn1-sdk) · [游戏与 WMMD 接入指南](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md) · [macOS 示例工程](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/macos) · [Godot 示例工程](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot) · [USB 协议](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/protocol.md)

<img src="https://raw.githubusercontent.com/r1cebank/elf-mn1-sdk/main/docs/cubes.png" alt="Mac 测试场景中位于屏幕前后的橙色、薄荷绿和蓝色立方体" width="240">

*Metal 测试场景的单视图截图。在索尼显示屏上，橙色立方体浮在白框前方，薄荷绿色立方体靠近屏幕平面，蓝色立方体位于后方。普通截图无法呈现裸眼 3D 效果。*

## 运行立方体演示

请使用 Rust 1.88 或更高版本。连接 USB 数据通道和 DisplayPort Alt Mode 视频通道，竖直摆放显示屏，摄像头朝上。将索尼显示屏设置为 3840×2160、60 Hz 的扩展桌面，关闭镜像、旋转、HDR 和缩放。先退出其他正在使用摄像头的应用。

```sh
git clone https://github.com/r1cebank/elf-mn1-sdk.git
cd elf-mn1-sdk
cargo run --locked --release --features desktop --example cubes -- --list
cargo run --locked --release --features desktop --example cubes -- --screen 1 --seconds 90
```

查看列表，将最后一条命令中的 1 换成索尼显示屏的编号。该命令会启动摄像头，演示持续 90 秒。面向屏幕，等待设备识别双眼。按空格键切换单视图，按 Esc 退出。添加 `--static` 可在不开启摄像头的情况下读取校准数据，并按正前方 400 mm 的固定视点渲染。

### macOS 原生应用

安装 Xcode 命令行工具后，在仓库根目录执行以下命令。生成的应用包含 AppKit 显示屏选择窗口和基于 Rust 的 Metal 渲染器。

```sh
bash examples/macos/build.sh
open "target/ELF-MN1 Cubes.app"
```

选择索尼显示屏，设置立体深度，并选择实时跟踪或固定视点。将 IPD 留空即可使用跟踪到的双眼间距。应用采用本地开发用的临时签名。

### Godot 4

```sh
cargo build --locked --release --features serial --example godot_bridge
```

导入 `examples/godot/project.godot`，关闭编辑器内嵌游戏模式，按 F5。选择索尼显示屏，确认辅助程序路径，然后单击 **Start tracked demo**。要接入现有游戏，请复制[节点脚本和着色器](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot)，将节点置于虚拟屏幕平面。辅助程序通过进程间管道通信，无需启动网络服务。

## 接入 0.2 版 SDK

```toml
[dependencies]
elf-mn1-sdk = { version = "0.2", features = ["desktop"] }
```

使用本地源码时，将 `version = "0.2"` 替换为 `path = "../elf-mn1-sdk"`。如需在发布前使用 main 分支，请改用 `git = "https://github.com/r1cebank/elf-mn1-sdk.git"`。从 0.1 升级的 USB 应用可以继续使用 `serial`。

| 功能选项 | 应用需要提供的部分 |
| --- | --- |
| 无 | 提供 `Transport` 实现或已录制的数据。编解码、校准、立体相机和 CPU 光学计算仅依赖 Rust 标准库。 |
| `serial` | 应用负责渲染。SDK 提供桌面端口发现和 `LivePanel` 后台跟踪。 |
| `gpu` | 使用 `StereoOutput::from_textures` 接入已有的 wgpu 30 纹理。自行提供眼位数据或同时启用 `serial`。 |
| `desktop` | 将 winit 0.30 事件循环和 wgpu 设备传给 `Display::open`。SDK 负责第二个窗口、摄像头和显示输出。 |

每帧只更新一次游戏逻辑和物理模拟，左右眼相机渲染同一时刻的场景。使用自定义渲染器时，对最新一帧应用一次设置即可。

```rust
use elf_mn1_sdk::display::{StereoFrame, StereoSettings};

fn prepare(frame: StereoFrame, ipd_mm: Option<f32>) -> std::io::Result<StereoFrame> {
    StereoSettings {
        depth: 0.8,
        guard_cycles: 0.045,
        ipd_mm,
        ..Default::default()
    }
    .apply(frame)
}
```

如果由 SDK 管理窗口，可直接调用 `display.render_with(settings, draw)`。深度系数在 0 到 1 之间，控制虚拟相机间距。可选的 IPD 参数以毫米为单位指定双眼总瞳距，同时保留跟踪到的双眼中点和连线方向。边界抑制、相位偏移和串扰补偿都在软件中完成。通过 `tracking_mut()` 可以调整跟踪平滑和运动预测。[接入指南](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md)介绍了投影矩阵、参数范围、WMMD、跟踪丢失和资源释放。

## USB 与诊断

```sh
cargo run --example decode
cargo run --example commands
cargo run --example commands -- 29
cargo run --features serial --example panel -- list
cargo run --features serial --example panel -- info
cargo run --features serial --example panel -- track
```

前三条命令可以离线运行。最后一条会启动摄像头并跟踪 5 秒。如果系统没有提供接口编号，请先确认端口用途，再在 `info` 或 `track` 后依次填写命令端口和通知端口。

下面两个示例使用 SDK 自身的功能开关。如果已在自己的应用中启用 SDK 的 `serial` 功能，只需复制第一个 `fn main()` 及其函数体，省略 `#[cfg]` 行。

### 读取校准数据

```rust,no_run
#[cfg(feature = "serial")]
fn main() -> std::io::Result<()> {
    use elf_mn1_sdk::{
        Calibration,
        serial::{Ports, discover},
    };

    let ports = Ports::from_ports(&discover()?)?;
    let mut panel = ports.connect()?;
    let calibration = Calibration::parse(&panel.calibration()?)?;
    println!(
        "Firmware {}. Panel size {:?} mm.",
        panel.firmware_version()?,
        calibration.panel_size
    );
    Ok(())
}

#[cfg(not(feature = "serial"))]
fn main() {}
```

### 读取一帧双眼位置

```rust,no_run
#[cfg(feature = "serial")]
fn main() -> std::io::Result<()> {
    use elf_mn1_sdk::{
        Calibration, Link, TrackingSession,
        serial::{Ports, Serial, discover},
    };
    use std::time::{Duration, Instant};

    let ports = Ports::from_ports(&discover()?)?;
    let mut panel = ports.connect()?;
    let calibration = Calibration::parse(&panel.calibration()?)?;
    let mut events = Link::new(Serial::open(&ports.notifications)?);
    let mut session = TrackingSession::start(&mut panel)?;
    let pose = session.next_pose(
        &mut events,
        &calibration,
        Instant::now() + Duration::from_secs(3),
    )?;
    println!("Left {:?} mm, right {:?} mm", pose.left_mm, pose.right_mm);
    session.stop()?;
    Ok(())
}

#[cfg(not(feature = "serial"))]
fn main() {}
```

暂停游戏时也要继续接收通知。`LivePanel` 在后台线程中完成这项工作。自行管理会话时，轮询会每隔 60 秒刷新一次状态。如果暂停轮询，请定期调用 `keep_alive()`。在实测固件上，约 75 秒没有刷新就会停止传输。调用 `stop()` 可以检查关闭会话时的错误。

### 自定义传输层

```rust
use elf_mn1_sdk::{Link, Transport};
use std::io;

fn identify<T: Transport>(port: T) -> io::Result<String> {
    Link::new(port).product_name()
}
```

每个 CDC 通道使用独立连接。读取操作要支持截止时间，写入操作要确保发送全部字节。每次命令交互最多可能阻塞 2 秒。写入超时后设备仍有可能已经执行了命令，重试前请先回读当前值。

### 命令目录

```rust
use elf_mn1_sdk::commands::{Evidence, lookup};

fn main() {
    let brightness = lookup(0x0f, 0).unwrap();
    assert_eq!(brightness.reply_len, Some(1));
    assert_eq!(lookup(0x29, 0).unwrap().evidence, Evidence::Silent);
}
```

目录包含 46 个命令项、76 种请求形式。实测固件对 40 种读取请求中的 14 种有响应，另外 26 种没有响应。4 种写入请求获得了确认，其余 32 种仅有主机端分析记录。查询目录不会向设备发送任何请求。SDK 不提供固件更新、重置或更改启动模式的接口。

## 兼容性与限制

已在搭载 Apple 芯片的 Mac 和一台固件版本为 `01.02.00` 的 ELF-MN1 上验证立体显示。CI 覆盖 macOS、Linux 和 Windows。Linux 与 Windows 尚未进行实机验证。头部移动时或明亮的前景物体边缘仍可能出现重影。请保持最终输出的像素一一对应。共享日志前，请删除设备序列号、校准数据中的标识信息和双眼坐标。

运行 `cargo test --locked --all-features` 可在不接设备的情况下执行测试。运行 `cargo doc --all-features --no-deps --open` 可查看 API 文档。

由 kari_mikumao 开发的独立社区项目，与索尼无隶属关系。采用 MIT 许可证。
