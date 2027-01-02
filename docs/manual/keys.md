# All shortcuts

[Manual](index.md)

| Keys | Action | Name |
|---|---|---|
| Ctrl+Shift+C | Copy | `copy` |
| Ctrl+Shift+V, Shift+Insert | Paste | `paste` |
| Ctrl+Shift+F | [Search](select.md#searching) | `search` |
| Ctrl+Shift+Space | [Select with the keys of vim](select.md#with-the-keys-of-vim) | `select` |
| Ctrl+Shift+O | [Labels](select.md#labels) | `labels` |
| Ctrl+Shift+Up, Ctrl+Shift+Down | [Previous, next prompt](commands.md) | `previous-prompt`, `next-prompt` |
| Ctrl+Shift+Y | [Copy the output of the last command](commands.md) | `copy-output` |
| Ctrl+Shift+N | Window in the same directory | `new-window` |
| Ctrl+Plus, Ctrl+Minus, Ctrl+0 | Text size | `zoom-in`, `zoom-out`, `zoom-reset` |
| Shift+PageUp, Shift+PageDown | Scroll a page | `page-up`, `page-down` |
| Shift+Home, Shift+End | Start, end of the history | `top`, `bottom` |

| Mouse | Action |
|---|---|
| Drag, double click, triple click | Select text, a word, a line |
| Middle click | Paste the selection |
| Ctrl+click | Open an address |
| Shift and any of these | The same while a program uses the mouse |

## Your own

Add shortcuts under `[keys]`, with the names from the table. The usual ones stay, and `"none"` gives
a key back to programs:

```toml
[keys]
"alt+c" = "copy"
"f11" = "search"
"ctrl+shift+f" = "none"
```

- Modifiers are `ctrl`, `alt` and `shift`.
- Keys are characters or `f1` to `f12`, `space`, `plus`, `enter`, `tab`, `backspace`, `escape`, `up`,
  `down`, `left`, `right`, `home`, `end`, `insert`, `delete`, `pageup`, `pagedown`.
- Write the character that appears: `ctrl+@`, not `ctrl+shift+2`.
- Keys that only add an accent to the next letter do not work.

The keys inside the selection mode cannot be changed.
