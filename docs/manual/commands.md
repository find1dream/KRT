# Commands, notifications and new windows

[Manual](index.md)

## Tell KRT about your commands

The shell has to say where a prompt and the output of a command begin. fish 4 does. For zsh, add
this to the end of `~/.zshrc`, after starship or another prompt is set up:

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration zsh)"
```

For bash 5.1 or later, add this to the end of `~/.bashrc`:

```sh
[[ $TERM_PROGRAM == KRT ]] && eval "$(krt --integration bash)"
```

Then open a new window. Other terminals are not affected.

## What it gives you

| Keys | Action |
|---|---|
| Ctrl+Shift+Up, Ctrl+Shift+Down | Go to the previous or the next prompt |
| Ctrl+Shift+Y | Copy the whole output of the last command |

It does not work through tmux, which draws the screen itself.

## Notifications

KRT can tell you when a long command ends while you look at another window. Put this at the top of
the configuration file:

```toml
notify_after = 10   # seconds; 0 turns it off
```

It needs the program `notify-send` and the lines for your shell from above. The notification says how
long the command took and whether it failed, but not which command it was.

## A window in the same directory

Ctrl+Shift+N opens another window in the directory of the program you are using. This works
without any setup.
