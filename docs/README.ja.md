# KRT — Kinescope Retro Terminal

[English](../README.md) | [简体中文](README.zh-CN.md) | 日本語

**[マニュアル](https://find1dream.github.io/KRT/manual/ja/)**

*古いガラスに、速いシェル。*

KRT は、温かみのある蛍光体の光を再現した、Rust 製のレトロな CRT ターミナルです。見た目は昔の
モニターでも、使い心地は現代のターミナルです。vim、tmux、htop が動作し、24 ビットカラーと、
中国語・日本語の表示と入力に対応しています。画面に変化がない間は再描画しません。

![琥珀色の文字とプログラムの色を表示した KRT](../image/color-amber.png)

## 色

蛍光色には任意の `#rrggbb` を指定できます。例：

| | | |
|---|---|---|
| ![琥珀](../image/amber.png) `"amber"` | ![緑](../image/green.png) `"green"` | ![白](../image/white.png) `"white"` |
| ![青](../image/blue.png) `"#4db8ff"` | ![赤](../image/red.png) `"#ff4433"` | ![紫](../image/violet.png) `"#c58cff"` |

`mode = "color"` にするとプログラムの色はそのまま残り、蛍光色は通常の文字だけに使われます：

| | | |
|---|---|---|
| ![カラーモード、琥珀の文字](../image/color-amber.png) `"amber"` | ![カラーモード、緑の文字](../image/color-green.png) `"green"` | ![カラーモード、白の文字](../image/color-white.png) `"white"` |

`machine` で昔の端末の画面を再現できます。各項目は引き続き調整できます。

| | | |
|---|---|---|
| ![IBM 3278](../image/machine-ibm3278.png) `"ibm3278"` | ![DEC VT100](../image/machine-vt100.png) `"vt100"` | ![DEC VT220](../image/machine-vt220.png) `"vt220"` |
| ![Apple II モニター](../image/machine-apple2.png) `"apple2"` | ![IBM 5153](../image/machine-ibm5153.png) `"ibm5153"` | ![Trinitron](../image/machine-trinitron.png) `"trinitron"` |

## 特徴

- **レトロな画面**：曲面ガラス、走査線、グロー、残光、周辺減光。お好みでノイズとちらつきも
  加えられます。どの効果も個別に調整したり、オフにしたりできます。
- **蛍光色は自由自在**：琥珀、緑、白、または好きな色を選べます。プログラムの色は明暗に変換する
  ことも、そのまま残すこともできます。
- **本格的なターミナル機能**：24 ビットカラー、マウス、ウィンドウ幅に合わせて折り返し直す
  スクロールバック、テキスト選択、クリップボード（OSC 52 により SSH 越しでも利用可能）、
  ブラケットペースト。
- **蛍光面に映る画像と動画**：`yazi`、`timg`、`kitten icat`、`chafa -f kitty`、
  `mpv --vo=kitty` などのプログラムが、走査線とグローのかかった画像を表示できます。kitty の
  グラフィックスプロトコルを使います。
- **中国語、日本語、絵文字**：全角文字とカラー絵文字に対応し、ロケールに応じてシステムのフォントを選びます。fcitx や
  IBus などの入力メソッドが使え、変換中の文字はカーソル位置に表示されます。
- **検索とリンク**：画面と履歴を検索できます。Ctrl を押しながらクリックすると URL が開きます。
- **軽量**：単体のプログラムで、追加のランタイムは不要です。変化がない間は再描画しません。
- **安全への配慮**：このリポジトリに `unsafe` コードはありません。ログにターミナルの内容は残らず、
  プログラムがクリップボードを読み取ることもできません。

## 消費電力

変化がない間は何も描画しないため、静止中のウィンドウは CPU も GPU も使いません。出力中の負荷を、
同じデスクトップ上の Alacritty と比較しました：

| | KRT | KRT（`power_saving` 有効） | Alacritty |
|---|---|---|---|
| 静止中：CPU、GPU | 0、0% | 0、0% | 0、0% |
| 毎秒 5 行：1 秒あたりの CPU 時間 | 16 ms | 3 ms | 3 ms |
| 毎秒 5 行：GPU 使用率 | 2% | ほぼ 0 | ほぼ 0 |
| 高速出力：1 秒あたりの CPU 時間 | 36 ms | 13 ms | 89 ms |
| 高速出力：GPU 使用率 | 19% | 1% | 23% |
| グラフィックスメモリ | 84 MB | 52 MB | 28 MB |
| メインメモリ | 約 65 MB | 約 65 MB | 約 40 MB |

「高速出力」は毎秒最大 200 行の出力です。KRT は描画の頻度を抑えるため、特殊効果のないターミナルより
負荷が低くなることもあります。測定環境は Alacritty 0.17.0、GeForce RTX 5080、3440x1440・120 Hz の
モニター、niri です。各項目の測定は約 7 秒間を 1 回のみで、その間ほかのプログラムも GPU を使って
いたため、数値は目安としてご覧ください。消費電力（ワット数）は測定していません。
数値はバージョン 0.1.0 のものです。

## インストール

Wayland または X11 を使う Linux で動作し、Vulkan ドライバーが必要です。

x86_64 向けには、[最新リリース](https://github.com/find1dream/KRT/releases/latest)にプログラム、デスクトップ
エントリー、設定例を含むアーカイブがあります。glibc 2.36 以降（Debian 12、Ubuntu 24.04 など）と、
Wayland または X11、xkbcommon、Vulkan ローダーのライブラリーが必要です。

Nix（flakes を有効にしておく必要があります）：

```sh
nix run github:find1dream/KRT              # 試す
nix profile install github:find1dream/KRT  # デスクトップエントリー付きでインストール
```

Cargo を使う場合は、Rust 1.99 以降のほか、C リンカー、Wayland または X11 のライブラリ、
xkbcommon、Vulkan ローダーが必要です：

```sh
git clone https://github.com/find1dream/KRT
cd KRT
cargo build --release
./target/release/krt
```

flake の入力として使う場合は、`packages.<system>.default` または `overlays.default` を指定します。

内蔵フォントにない日本語や中国語などの文字は、Noto Sans CJK など、システムにインストールされた
フォントで表示されます。

## 使い方

```
krt                      シェルを起動
krt -e htop              プログラムを実行
krt -d ~/src             指定したディレクトリで起動
krt -c other.toml        別の設定ファイルを使用
```

シェルの起動時に、約 1 秒間バナーが表示されます。何かキーを押すとスキップできます。

| キー | 動作 |
|---|---|
| Ctrl+Shift+C、Ctrl+Shift+V | コピー、貼り付け |
| Ctrl+プラス、Ctrl+マイナス、Ctrl+0 | 文字の大きさ |
| Shift+PageUp、Shift+PageDown | スクロール |
| Ctrl+Shift+F | 画面と履歴を検索 |
| Ctrl+Shift+Space | vim のキーで選択 |
| Ctrl+Shift+O | 画面上のアドレス、パス、コミットを文字キーで開く・コピーする |
| Ctrl+Shift+↑、Ctrl+Shift+↓、Ctrl+Shift+Y | プロンプト間の移動、直前のコマンドの出力をコピー（[シェルに 1 行の追加](manual/ja/commands.md)が必要） |
| Ctrl+Shift+N | 同じディレクトリで新しいウィンドウ |

**そのほかは[マニュアル](manual/ja/index.md)にあります**：選択、画像、昔の機械、透過とぼかし、音、通知、すべての設定とショートカット、困ったときの対処。

## 設定

変えたいものだけを `~/.config/krt/config.toml` に書きます。保存すると、開いているウィンドウにすぐ反映されます。

```toml
[screen]
mode = "mono"        # "color" にするとプログラムの色を残す
phosphor = "green"   # "amber"、"white"、"#rrggbb" も可
opacity = 0.9        # 透けるガラス

[effects]            # 0（オフ）から 1 まで
curvature = 0.2
glow = 0.3
```

音、通知、透過、ノイズ、ちらつきは標準でオフです。ノート PC がバッテリーで動いている間は、自動で電力を節約します。[すべての設定](manual/ja/settings.md)

## 制限事項

KRT はまだ若いプロジェクトで、現在のバージョンは 0.3.0 です。タブと画面分割（tmux を使って
ください）、合字、Sixel 画像、点滅する文字には対応していません。
Windows と macOS にも対応していません。細かな設計上の判断は
[`DECISIONS.md`](DECISIONS.md)（英語）にまとめています。

診断情報が必要なときは、環境変数 `KRT_LOG=krt=debug` を設定してください。ログにターミナルの内容が
含まれることはありません。

## 開発

作業はすべて podman コンテナの中で行います：

```sh
scripts/dev scripts/check           # フォーマット、lint、テスト
scripts/dev scripts/gui-smoke       # Wayland で実際のウィンドウをテスト
scripts/dev scripts/gui-smoke-x11   # X11 で実際のウィンドウをテスト
scripts/dev scripts/images          # 上の画像を再生成
```

[`PLAN.md`](PLAN.md) と [`DECISIONS.md`](DECISIONS.md)（いずれも英語）もご覧ください。

## ライセンス

GPL-3.0-or-later です。同梱の IBM 3270 フォントには独自の
[ライセンス](../assets/fonts/3270-LICENSE.txt)があります。

[cool-retro-term](https://github.com/Swordfish90/cool-retro-term) に着想を得ていますが、コードや
素材は使用していません。
