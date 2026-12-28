# Record on the Linux sandbox (ssh tuivirbox) with VHS 2.x.
# Put the intended Tuivir build first on PATH. Use an isolated XDG_STATE_HOME
# and TUIVIR_CONFIG_FILE with theme = "mocha"; export COLORTERM=truecolor.
# The newest Docker container should be a disposable running Alpine container
# named tuivir-demo-web, with periodic logs and CPU/memory limits.
# Docker and Incus must be available. Existing resources are only inspected.
Output "tuivir-demo.gif"
Set Shell "bash"
Set Width 1400
Set Height 800
Set FontSize 19
Set FontFamily "DejaVu Sans Mono"
Set Theme "Catppuccin Mocha"
Set Padding 16
Set Framerate 12
Set TypingSpeed 65ms
Hide
Type@1ms "tuivir"
Enter
Sleep 3s
Show
Sleep 2s
Enter
Right
Sleep 3s
Screenshot "demo-logs.png"
Right
Sleep 3s
Right
Sleep 3s
Screenshot "demo-settings.png"
Type "2"
Type ":"
Sleep 2s
Type "shell"
Sleep 2s
Screenshot "demo-palette.png"
Escape
Type "e"
Sleep 2s
Type "uname -sr"
Enter
Sleep 2s
Type "cat /etc/os-release"
Enter
Sleep 3s
Screenshot "demo-shell.png"
Ctrl+t
Type "q"
Type "]"
Sleep 3s
Type "2"
Down
Enter
Sleep 3s
Screenshot "demo-incus.png"
Type "["
Sleep 2s
Type "2"
Enter
Left
Sleep 2s
Left
Sleep 2s
Left
Sleep 2s
