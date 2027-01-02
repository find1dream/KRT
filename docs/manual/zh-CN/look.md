# 外观和声音

[使用手册](index.md)

这里的内容都写在 `~/.config/krt/config.toml` 里，保存后立即生效。

## 颜色

```toml
[screen]
mode = "mono"        # 单色，像老终端
phosphor = "amber"   # 也可以是 "green"、"white" 或任意 "#rrggbb"
```

`mode = "color"` 会保留程序自己的颜色，荧光色只用于普通文字，这时 `"white"` 最中性。经常看 diff 的话建议用彩色模式：单色下，红和绿只有亮度差别。

## 老机器

在文件最上方写一行，就能模仿一种老屏幕：

```toml
machine = "vt220"
```

| | |
|---|---|
| `"ibm3278"` | 绿色，淡出很慢 |
| `"vt100"` | 白色，弧度很大 |
| `"vt220"` | 琥珀色 |
| `"apple2"` | 绿色，扫描线很粗 |
| `"ibm5153"` | 最早的 PC 彩色显示器 |
| `"trinitron"` | 晚期的彩色显像管，几乎是平的 |

`[screen]` 和 `[effects]` 里写的设置优先于 `machine`，想让它决定的项目请从文件里删掉。

## 例子

柔和，适合整天工作：

```toml
[effects]
curvature = 0.1
scanlines = 0.2
glow = 0.25
persistence = 0
vignette = 0.15
```

老化的显像管，会一直重绘，比较耗电：

```toml
[effects]
curvature = 0.5
scanlines = 0.6
glow = 0.8
persistence = 0.7
noise = 0.3
flicker = 0.2
```

全部关闭：把所有效果设为 0。

## 玻璃

```toml
[screen]
opacity = 0.8
```

没有发光的地方会透出桌面。如果在明亮的桌面上文字显得发晕，把 `glow` 降到 0.3 左右，或调高 `opacity`。程序自己设了背景色的地方仍然不透明。如果 vim 给整个屏幕设了背景色，可以用 `:hi Normal ctermbg=NONE guibg=NONE` 去掉。

窗口后面的模糊由桌面负责。KDE 会自动模糊，GNOME 没有这项设置，niri 26.04 以上需要这条规则：

```kdl
window-rule {
    match app-id="^krt$"
    draw-border-with-background false
    background-effect {
        blur true
    }
}
```

## 声音

```toml
[sound]
start = 0.3   # 显像管开机
keys = 0.3    # 每次按键
hum = 0.1     # 电流嗡鸣，只在窗口有焦点时响
```

数字是音量，从 0 到 1，0 为关闭。声音由 KRT 自己合成，用 `pw-cat`、`pacat` 或 `aplay` 播放。在桌面的音量面板里可以单独调节 KRT。所有按键的声音都一样，别人听不出你在打什么。嗡鸣会一直播放，多耗一点电。
