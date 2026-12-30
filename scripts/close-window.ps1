# acm の本体のウィンドウに「閉じる」(WM_CLOSE) を送る。× ボタンと同じ経路。check-installer.mjs が使う。
#
# taskkill は使わない。画面が出る前は本体のウィンドウがまだ隠れていて、Tauri の内部用のウィンドウ
# (Tao Thread Event Target) だけが閉じ、アプリが終われなくなる。
param([Parameter(Mandatory)][uint32]$Id)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class AcmWindow {
  delegate bool Each(IntPtr window, IntPtr arg);
  [DllImport("user32")] static extern bool EnumWindows(Each each, IntPtr arg);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  public static int Close(uint id) {
    int sent = 0;
    EnumWindows((window, arg) => {
      uint process;
      GetWindowThreadProcessId(window, out process);
      var name = new StringBuilder(256);
      GetClassName(window, name, name.Capacity);
      if (process == id && name.ToString() == "Tauri Window" && PostMessage(window, 0x0010, IntPtr.Zero, IntPtr.Zero)) sent++;
      return true;
    }, IntPtr.Zero);
    return sent;
  }
}
'@
$sent = [AcmWindow]::Close($Id)
if ($sent -ne 1) {
  Write-Output "本体のウィンドウが 1 つではない: $sent"
  exit 1
}
