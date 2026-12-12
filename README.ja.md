# elf-mn1-sdk

[English](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.md) · [日本語](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.ja.md) · [简体中文](https://github.com/r1cebank/elf-mn1-sdk/blob/main/README.zh-CN.md)

ソニーの空間再現ディスプレイ ELF-MN1 に、Rust や Godot、自作のレンダラーから裸眼立体映像を表示するための SDK です。USB 経由で本体のキャリブレーションデータと両眼の位置を取得し、左右の映像を合成して DisplayPort に出力します。Unity やソニー製のランタイムは不要です。

[API](https://docs.rs/elf-mn1-sdk) · [ゲーム・WMMD への組み込み](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md) · [macOS サンプル](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/macos) · [Godot サンプル](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot) · [USB プロトコル](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/protocol.md)

<img src="https://raw.githubusercontent.com/r1cebank/elf-mn1-sdk/main/docs/cubes.png" alt="Mac 版のテストシーンで画面の前後に並ぶオレンジ、ミント、青の立方体" width="240">

*Metal のテストシーンを単眼表示で撮影した画像です。実機では白い枠を基準に、オレンジの立方体が手前、ミント色が画面付近、青が奥に見えます。通常のスクリーンショットでは立体感を再現できません。*

## 立方体のデモを実行する

Rust 1.88 以降を使用します。USB データ通信と DisplayPort Alt Mode の両方が使えるように接続し、カメラが上になる向きで設置してください。拡張デスクトップを 3840×2160、60 Hz に設定し、ミラーリング、画面回転、HDR、拡大縮小を無効にします。カメラを使用中のアプリは閉じてください。

```sh
git clone https://github.com/r1cebank/elf-mn1-sdk.git
cd elf-mn1-sdk
cargo run --locked --release --features desktop --example cubes -- --list
cargo run --locked --release --features desktop --example cubes -- --screen 1 --seconds 90
```

一覧を確認し、最後のコマンドの 1 を実機の画面番号に置き換えます。カメラが 90 秒間作動します。画面に顔を向け、両眼を検出するまで待ちます。スペースキーで単眼表示に切り替え、Esc キーで終了できます。`--static` を付けると、カメラを起動せずに本体の補正値を読み込み、正面 400 mm の位置を想定して描画します。

### macOS ネイティブアプリ

Xcode コマンドラインツールをインストールし、リポジトリのルートで次のコマンドを実行します。AppKit の画面選択ダイアログと Rust の Metal レンダラーを含むアプリをビルドします。

```sh
bash examples/macos/build.sh
open "target/ELF-MN1 Cubes.app"
```

ソニーの画面を選び、奥行きと追跡の有無を設定します。IPD 欄を空にすると、カメラが検出した両眼の間隔を使います。このアプリにはローカル開発用のアドホック署名が付きます。

### Godot 4

```sh
cargo build --locked --release --features serial --example godot_bridge
```

`examples/godot/project.godot` をインポートし、ゲームのエディター内埋め込みを無効にして F5 を押します。ソニーの画面を選択し、ヘルパーのパスを確認して **Start tracked demo** をクリックします。既存のゲームには[ノードとシェーダー](https://github.com/r1cebank/elf-mn1-sdk/tree/main/examples/godot)をコピーし、画面の基準面にノードを配置してください。ヘルパーとの通信にはプロセス間のパイプを使い、ネットワークサービスは起動しません。

## バージョン 0.2 を組み込む

```toml
[dependencies]
elf-mn1-sdk = { version = "0.2", features = ["desktop"] }
```

ローカルのソースを使う場合は `version = "0.2"` を `path = "../elf-mn1-sdk"` に置き換えます。公開前に main を試す場合は `git = "https://github.com/r1cebank/elf-mn1-sdk.git"` を指定します。0.1 から移行する USB アプリでは引き続き `serial` を使えます。

| 機能 | アプリ側で用意するもの |
| --- | --- |
| 指定なし | `Transport` の実装または記録済みデータ。通信処理、補正、ステレオカメラ、CPU による光学計算は標準ライブラリだけで動作します。 |
| `serial` | 描画処理。SDK がポート検出と `LivePanel` のバックグラウンド処理を担当します。 |
| `gpu` | wgpu 30 のテクスチャを `StereoOutput::from_textures` に渡します。視点情報を別途渡すか `serial` を追加します。 |
| `desktop` | winit 0.30 のイベントループと wgpu デバイスを `Display::open` に渡します。追加ウィンドウ、カメラ、出力は SDK が管理します。 |

ゲームの進行と物理演算はフレームごとに一度だけ更新し、同じ状態を左右のカメラで描画します。自作レンダラーでは、取得した最新フレームに設定を一度だけ適用します。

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

SDK がウィンドウを管理する場合は `display.render_with(settings, draw)` を直接呼び出します。奥行きは 0～1 の範囲で仮想カメラの間隔を調整します。瞳孔間距離（IPD）は両眼の中心と向きを維持したまま、左右の瞳孔間の全距離を mm で指定できます。境界付近の光量、位相、クロストークの補正はソフトウェア側で調整します。`tracking_mut()` で追跡の安定化と動きの予測を変更できます。投影行列、設定範囲、WMMD、追跡の中断と終了処理は[組み込みガイド](https://github.com/r1cebank/elf-mn1-sdk/blob/main/docs/display.md)を参照してください。

## USB と診断

```sh
cargo run --example decode
cargo run --example commands
cargo run --example commands -- 29
cargo run --features serial --example panel -- list
cargo run --features serial --example panel -- info
cargo run --features serial --example panel -- track
```

最初の 3 つは実機なしで動作します。最後のコマンドは 5 秒間追跡します。OS からインターフェース番号を取得できない場合は、ポートの役割を確認し、`info` または `track` の後にコマンド用、通知用の順で指定します。

以下の 2 例では SDK 側の機能フラグを使っています。別のアプリで SDK の `serial` 機能を有効にしている場合は、`#[cfg]` の行を除き、最初の `fn main()` とその本体だけをコピーしてください。

### 補正データを読み込む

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

### 両眼の位置を一度取得する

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

ゲームを一時停止しても通知の受信を続けてください。`LivePanel` は専用スレッドで受信します。手動でセッションを管理する場合、ポーリング中は 60 秒ごとに状態を更新します。ポーリングを止める場合は `keep_alive()` を呼び出してください。検証したファームウェアでは更新しないと約 75 秒で配信が止まりました。終了時のエラーを確認するには `stop()` を呼び出します。

### 独自の通信方式を使う

```rust
use elf_mn1_sdk::{Link, Transport};
use std::io;

fn identify<T: Transport>(port: T) -> io::Result<String> {
    Link::new(port).product_name()
}
```

CDC チャンネルごとに別のリンクを用意し、読み取り期限と全バイトの書き込みを実装します。各コマンドの応答待ちは最長 2 秒です。書き込みがタイムアウトしても反映済みの場合があるため、再試行の前に値を読み戻してください。

### コマンド一覧

```rust
use elf_mn1_sdk::commands::{Evidence, lookup};

fn main() {
    let brightness = lookup(0x0f, 0).unwrap();
    assert_eq!(brightness.reply_len, Some(1));
    assert_eq!(lookup(0x29, 0).unwrap().evidence, Evidence::Silent);
}
```

46 項目、76 種類の要求を収録しています。検証した実機では読み取り 40 種類のうち 14 種類が応答し、26 種類は応答しませんでした。書き込み 4 種類で応答を確認し、残りの 32 種類はホスト側の解析結果として記載しています。一覧の検索では通信は発生しません。ファームウェア更新、初期化、ブートモード変更の API は提供していません。

## 動作環境と制約

Apple シリコン搭載 Mac と ELF-MN1 1 台（ファームウェア `01.02.00`）で立体表示を確認しました。CI の対象は macOS、Linux、Windows です。Linux と Windows での実機動作は未確認です。頭を動かしたときや、手前の明るい物体の輪郭に二重像が残ることがあります。出力画像を拡大縮小しないでください。ログを共有する前にシリアル番号、補正データの識別情報、眼の位置を削除してください。

実機不要のテストは `cargo test --locked --all-features`、API の閲覧は `cargo doc --all-features --no-deps --open` で実行できます。

kari_mikumao による非公式のコミュニティプロジェクトです。ソニーとの提携関係はありません。MIT ライセンス。
