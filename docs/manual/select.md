# Selecting, searching and labels

[Manual](index.md)

## With the mouse

Drag to select, double click for a word, triple click for a line. Ctrl+Shift+C copies, and the
middle button pastes what is selected. Ctrl+click opens an address. While a program such as vim
or htop uses the mouse itself, hold Shift as well.

## With the keys of vim

Ctrl+Shift+Space starts the selection mode and ends it. The program does not see your keys
meanwhile, and the text you look at stays in place while new output arrives. A sign in the upper
right corner shows the mode:

| Sign | Meaning |
|---|---|
| `◆ VIM` | The keys move the cursor |
| `► VISUAL` | Selecting characters |
| `≡ LINE` | Selecting whole lines |
| `■ BLOCK` | Selecting a rectangle |
| `↓ COPY` | Choosing a label to copy |
| `↗ OPEN` | Choosing a label to open |

| Keys | Action |
|---|---|
| `h` `j` `k` `l`, arrows | Left, down, up, right |
| `w` `b` `e`, `W` `B` `E` | Next word, word before, end of the word; capitals only stop at spaces |
| `0` `^` `$` | Start of the line, first character, end of the line |
| `gg` `G` | Start of the history, end |
| `H` `M` `L` | Top, middle and bottom of the view |
| `{` `}` | Paragraph before, next paragraph |
| `t` `T` and a character | To just before it, forwards or backwards; `;` and `,` repeat |
| Ctrl+U, Ctrl+D, Ctrl+B, Ctrl+F | Half a page up, down, a page up, down |
| `v`, `V`, Ctrl+V | Select characters, lines, a rectangle; `o` goes to the other end |
| `y` | Copy |
| `/` `?`, then `n` `N` | Search down or up, next match, match before |
| `f`, `F` | Labels to copy, labels to open |
| Enter | Open the address at the cursor |
| Esc | Drop the selection, then leave |
| `i`, `q`, Ctrl+C | Leave |

A number before a key repeats it: `5j` goes five lines down. In Chinese and Japanese text, which
has no spaces, `w` stops where the script changes. Input methods are off in this mode and come back
for the text of a search.

## Labels

Ctrl+Shift+O puts letters on every address, path and commit in view. Type them: an address opens, a
path or commit is copied. When there are many, some have two letters. Esc cancels.

In the selection mode, `f` shows labels that always copy, addresses too, and `F` shows those that
open.

A link can show one address and lead to another. Such an address does not open at once: KRT shows the
real one at the bottom, and Enter opens it.

## Searching

Ctrl+Shift+F searches the screen and the history.

| Keys | Action |
|---|---|
| Enter, Up | Older match |
| Shift+Enter, Down | Newer match |
| Esc | End; the match stays selected and can be copied |

Capital letters only matter if you type some: `error` also finds `Error`, but `Error` does not find
`error`. With `/` in the selection mode, Enter goes to the match and lets you go on from there.
