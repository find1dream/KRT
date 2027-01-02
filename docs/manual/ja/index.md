# KRT マニュアル

[English](../index.md) | [简体中文](../zh-CN/index.md) | 日本語

![琥珀色の KRT](https://raw.githubusercontent.com/find1dream/KRT/main/image/color-amber.png)

1. はじめに（このページ）
2. [選択・検索・ラベル](select.md)
3. [コマンド・通知・新しいウィンドウ](commands.md)
4. [画像と動画](images.md)
5. [見た目と音](look.md)
6. [すべての設定](settings.md)
7. [すべてのショートカット](keys.md)
8. [困ったときは](problems.md)

## はじめに

[README](https://github.com/find1dream/KRT/blob/main/docs/README.ja.md#インストール) のとおりにインストールし、メニューから、または `krt` で起動します。起動画面が 1 秒ほど表示され、どのキーでもスキップできます。その後はほかの端末と同じです。中でシェルが動き、シェルが終わるとウィンドウも閉じます。

```
krt                      シェルを起動
krt -e htop              プログラムを実行（-e より後ろはすべてその引数）
krt -d ~/src             ディレクトリを指定して起動
krt -c other.toml        別の設定ファイルを使う
```

最初の日はこれだけで十分です。

| キー | 動作 |
|---|---|
| Ctrl+Shift+C、Ctrl+Shift+V | コピー、貼り付け |
| Ctrl+プラス、Ctrl+マイナス、Ctrl+0 | 文字を大きく、小さく、元に戻す |
| Shift+PageUp、Shift+PageDown | 履歴をスクロール |
| Ctrl+Shift+F | 検索 |
| Ctrl+Shift+O | 画面上の対象を文字キーで開く・コピーする |

## 好みに合わせる

KRT は `~/.config/krt/config.toml` を読みます。最初は存在しないので、変えたい行だけを書いて作成します。

```toml
[screen]
phosphor = "green"
opacity = 0.9

[effects]
curvature = 0.15
```

保存すると、開いているウィンドウにすぐ反映されます。間違いがあるとウィンドウのタイトルに表示され、前の設定がそのまま使われます。そのまま使える例は[見た目と音](look.md)にあります。

## 最初からオンのものとオフのもの

曲面ガラス、走査線、グロー、残光、起動画面、ウィンドウを開くときの動きはオンです。音、通知、透過、ノイズ、ちらつきはオフで、オンにするまで負荷はありません。ノート PC がバッテリーで動いている間は、自動で電力を節約します。
