# すべてのショートカット

[マニュアル](index.md)

| キー | 動作 | 名前 |
|---|---|---|
| Ctrl+Shift+C | コピー | `copy` |
| Ctrl+Shift+V、Shift+Insert | 貼り付け | `paste` |
| Ctrl+Shift+F | [検索](select.md#検索) | `search` |
| Ctrl+Shift+Space | [vim のキーで選択](select.md#vim-のキーで) | `select` |
| Ctrl+Shift+O | [ラベル](select.md#ラベル) | `labels` |
| Ctrl+Shift+↑、Ctrl+Shift+↓ | [前のプロンプト、次のプロンプト](commands.md) | `previous-prompt`、`next-prompt` |
| Ctrl+Shift+Y | [直前のコマンドの出力をコピー](commands.md) | `copy-output` |
| Ctrl+Shift+N | 同じディレクトリで新しいウィンドウ | `new-window` |
| Ctrl+プラス、Ctrl+マイナス、Ctrl+0 | 文字の大きさ | `zoom-in`、`zoom-out`、`zoom-reset` |
| Shift+PageUp、Shift+PageDown | 1 ページスクロール | `page-up`、`page-down` |
| Shift+Home、Shift+End | 履歴の先頭、末尾 | `top`、`bottom` |

| マウス | 動作 |
|---|---|
| ドラッグ、ダブルクリック、トリプルクリック | 文字、単語、行を選択 |
| 中ボタン | 選択中の文字を貼り付け |
| Ctrl+クリック | アドレスを開く |
| Shift を押しながら | プログラムがマウスを使っている間も同じ操作ができる |

## 自分で決める

`[keys]` の下に、表の名前を使って追加します。元のショートカットは残ります。`"none"` はそのキーをプログラムに渡します。

```toml
[keys]
"alt+c" = "copy"
"f11" = "search"
"ctrl+shift+f" = "none"
```

- 修飾キーは `ctrl`、`alt`、`shift` です。
- キーは文字、または `f1` から `f12`、`space`、`plus`、`enter`、`tab`、`backspace`、`escape`、`up`、`down`、`left`、`right`、`home`、`end`、`insert`、`delete`、`pageup`、`pagedown` です。
- 実際に入力される文字を書きます。`ctrl+shift+2` ではなく `ctrl+@` です。
- 次の文字にアクセント記号を付けるだけのキーは使えません。

選択モードの中のキーは変更できません。
