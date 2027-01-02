# 見た目と音

[マニュアル](index.md)

ここにある設定はすべて `~/.config/krt/config.toml` に書き、保存するとすぐに反映されます。

## 色

```toml
[screen]
mode = "mono"        # 古い端末のような単色
phosphor = "amber"   # "green"、"white"、または任意の "#rrggbb"
```

`mode = "color"` ではプログラムの色を残し、蛍光体の色は普通の文字だけに使います。このときは `"white"` が最も自然です。diff をよく読むならカラーをおすすめします。単色では、赤と緑の違いは明るさだけになります。

## 昔の機械

ファイルの先頭に 1 行書くと、昔の画面を再現します。

```toml
machine = "vt220"
```

| | |
|---|---|
| `"ibm3278"` | 緑。ゆっくり消える |
| `"vt100"` | 白。曲面が強い |
| `"vt220"` | 琥珀色 |
| `"apple2"` | 緑。走査線が粗い |
| `"ibm5153"` | 初期の PC のカラーモニター |
| `"trinitron"` | 後期の、ほぼ平らなカラーブラウン管 |

`[screen]` と `[effects]` に書いた設定は `machine` より優先されます。`machine` に任せたい項目はファイルから消してください。

## 例

一日中使える、落ち着いた見た目：

```toml
[effects]
curvature = 0.1
scanlines = 0.2
glow = 0.25
persistence = 0
vignette = 0.15
```

くたびれたブラウン管。描き続けるため電力を使います：

```toml
[effects]
curvature = 0.5
scanlines = 0.6
glow = 0.8
persistence = 0.7
noise = 0.3
flicker = 0.2
```

すべてオフにするには、効果をすべて 0 にします。

## ガラス

```toml
[screen]
opacity = 0.8
```

光っていないところからデスクトップが透けて見えます。明るいデスクトップの上で文字がにじんで見えるときは、`glow` を 0.3 くらいに下げるか、`opacity` を上げてください。独自の背景色があるところは不透明なままです。vim が画面全体に背景色を付けているときは、`:hi Normal ctermbg=NONE guibg=NONE` で消せます。

後ろのぼかしはデスクトップの役目です。KDE は自動でぼかし、GNOME にはその設定がなく、niri 26.04 以降では次の規則が必要です。

```kdl
window-rule {
    match app-id="^krt$"
    draw-border-with-background false
    background-effect {
        blur true
    }
}
```

## 音

```toml
[sound]
start = 0.3   # ブラウン管の電源が入る音
keys = 0.3    # キーを押す音
hum = 0.1     # 電源のうなり。ウィンドウにフォーカスがある間だけ
```

数字は 0 から 1 の音量で、0 はオフです。音は KRT が自分で作り、`pw-cat`、`pacat`、`aplay` のいずれかで再生します。デスクトップの音量設定では KRT として表示されます。どのキーも同じ音なので、何を入力したかを聞き取られることはありません。うなりは鳴り続けるため、少し電力を使います。
