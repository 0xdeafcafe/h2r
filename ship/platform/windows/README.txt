h2recomp for Windows (x64)

  h2.exe          the game and its command line (h2 help)
  h2studio.exe    Studio, the editor
  level-view.exe  draws a level for Studio before its game is up; keep it here
  texture-upscale-run.exe  runs Studio's local texture model; keep it here
  lld-link.exe    links the game module on the first start; no other tools needed

Needs Windows 10 version 1803 or later and a GPU with DirectX 12.
You supply your own Halo 2 disc image:

  h2.exe play "D:\Games\Halo 2.iso"

The first start builds the game module (a few minutes). Saves and settings
live in %LOCALAPPDATA%\h2recomp.
