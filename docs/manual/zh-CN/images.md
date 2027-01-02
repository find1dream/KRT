# 图片和视频

[使用手册](index.md)

KRT 显示的是真正的图片，并且和其他内容一样带有扫描线、辉光和荧光色。程序需要支持 kitty 图形协议：

```sh
yazi                          # 带预览的文件管理器
chafa -f kitty picture.png
timg -p kitty picture.png
kitten icat picture.png
mpv --vo=kitty video.mp4      # 按 q 退出
```

图片跟着文字滚动，保留在历史里，运行 `clear` 后消失。

默认的 `mode = "mono"` 下，图片只有荧光色的明暗。想看原来的颜色：

```toml
[screen]
mode = "color"
```

## 在 tmux 里

需要在 `~/.tmux.conf` 里允许，tmux 才会传递图片：

```
set -g allow-passthrough on
```

程序本身也要支持 tmux，`yazi`、`chafa` 和 `kitten icat` 都支持。

## 限制

- 不支持较老的 Sixel 协议。
- 程序必须把图片内容直接发过来。KRT 不会按程序给出的文件名去打开文件，这样其他电脑上的程序就无法探测你有哪些文件。
- 所有图片最多共占 256 MB，超出时丢弃最旧的。每边最多 10 000 像素。
- 播放视频会一直重绘屏幕，更耗电。
