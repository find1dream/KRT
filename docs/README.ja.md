# KRT — Kinescope Retro Terminal

[English](../README.md) | [简体中文](README.zh-CN.md) | 日本語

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
| Shift+Insert、中クリック | クリップボードを貼り付け、選択中のテキストを貼り付け |
| Ctrl+プラス、Ctrl+マイナス、Ctrl+0 | 文字サイズの変更 |
| Shift+PageUp/PageDown/Home/End | スクロール |
| Ctrl+Shift+F | 検索。Enter と ↑ で古い方へ、↓ で新しい方へ、Esc で終了 |
| Ctrl+Shift+Space | vim のキーで選択。`h j k l w b e 0 $ gg G` で移動、`v`・`V`・Ctrl+V で選択、`y` でコピー、`/` と `n` で検索、Esc で終了。右上に現在のモードを表示 |
| Ctrl+Shift+O | 画面内のアドレス、パス、コミットに文字を表示し、その文字を打つとアドレスは開き、それ以外はコピー。対象が多いと2文字になり、Esc で取り消し。表示と異なるアドレスは Enter で開く。選択中は `F` で同じ動作、`f` は常にコピー |
| Ctrl+Shift+↑、Ctrl+Shift+↓ | 前または次のプロンプトへ移動 [*](#コマンド) |
| Ctrl+Shift+Y | 直前のコマンドの出力をコピー [*](#コマンド) |
| Ctrl+Shift+N | 同じディレクトリで新しいウィンドウを開く |
| Ctrl+クリック | アドレスを開く（プログラムがマウスを使用中は Ctrl+Shift+クリック） |
| ダブルクリック、トリプルクリック | 単語を選択、行を選択 |
| Shift+マウス | プログラムがマウスを使用中でもテキストを選択 |

キーは変更できます。設定例の `[keys]` をご覧ください。

### コマンド

KRT はプロンプト間の移動、コマンドの出力のコピーができます。また、時間のかかるコマンドが、別のウィンドウを見ている間に終わると、デスクトップ通知で知らせることもできます。標準では無効で、`notify_after = 10` と書くと、10 秒以上かかったものを知らせます（`notify-send` が必要）。そのためには、コマンドの始まりをシェルが端末に伝える必要があります。fish 4 は標準で対応しています。zsh では次の行を `~/.zshrc` の最後に、bash（5.1 以降）では `zsh` を `bash` に変えて `~/.bashrc` に追加してください。

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration zsh)"
```

## 設定

[`config.example.toml`](../assets/config.example.toml) を `~/.config/krt/config.toml` に
コピーしてください。保存するとすぐに反映され、間違いがあればウィンドウのタイトルに表示されます。各効果の強さは 0 から 1 で、0 にするとオフになります：

```toml
[screen]
mode = "mono"        # "color" にするとプログラムの色を残す
phosphor = "green"   # ほかに "amber"、"white"、"#rrggbb"

[effects]
curvature = 0
scanlines = 0.2
```

| 効果 | 既定値 | 説明 |
|---|---|---|
| `curvature` | 0.3 | ガラスの曲がり具合。マウスの位置も補正されます |
| `scanlines` | 0.35 | 暗い横線。モニターの画素に揃うため、文字は鮮明なままです |
| `glow` | 0.5 | 明るい文字のまわりの光 |
| `persistence` | 0.3 | 古い文字がすぐに消えず、徐々に薄れます |
| `vignette` | 0.3 | 画面の四隅が暗くなります |
| `mask` | 0 | カラーブラウン管の赤・緑・青の縞 |
| `noise` | 0 | 動くノイズ。画面を常に再描画します |
| `flicker` | 0 | 明るさのちらつき。画面を常に再描画します |

ファイルの先頭に `machine = "vt220"` と書くと、これらの既定値が変わります。`machine` に任せたい項目はファイルから削除してください。ウィンドウを開くと画面が広がり、閉じると一点に縮みます。不要な場合は `animation = false` を設定してください。

ノート PC がバッテリーで動いている間は、自動で電力を節約します。ファイルの先頭に
`power_saving = true` と書くと常に節約し、`false` にすると節約しません。節約中は残光、グロー、
ノイズ、ちらつき、うなりをオフにし、出力中の描画を毎秒 30 回までに抑えます。節約しない場合は、変化の
たびに薄れていく文字を毎秒 30 回、約 3 分の 1 秒間描画し、その後は次の変化まで何も描画しません。

シェル、フォント、ウィンドウサイズ、スクロールバック、バナーも同じファイルで設定します。フォント以外は
新しいウィンドウから有効になります。

### 音

標準では鳴りません。電源を入れた音、キーの音、ウィンドウにフォーカスがある間の電源のうなりを、それぞれ有効にできます。`pw-cat`（PipeWire）、`pacat`、`aplay` のいずれかが必要です。

```toml
[sound]
start = 0.5   # 電源を入れた音
keys = 0.5    # キー
hum = 0.2     # うなり
```

### 背景の透過

`[screen]` に `opacity = 0.8` と書くと、ガラス越しにデスクトップが見えるようになります。文字と
グローの明るさは変わらず、プログラムが背景色を指定したセルは不透明のままです。

ウィンドウの背後をぼかす処理はデスクトップ側の役割です。KDE では追加の設定は不要です。niri 26.04
以降では、niri の設定に次のルールを追加してください：

```kdl
window-rule {
    match app-id="^krt$"
    draw-border-with-background false
    background-effect {
        blur true
    }
}
```

## 制限事項

KRT はまだ若いプロジェクトで、現在のバージョンは 0.2.0 です。タブと画面分割（tmux を使って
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
