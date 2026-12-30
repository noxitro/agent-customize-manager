param([int]$Id, [string]$When)
Add-Type @'
using System; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
public static class W {
  delegate bool P(IntPtr h, IntPtr l);
  [DllImport("user32")] static extern bool EnumWindows(P p, IntPtr l);
  [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32")] static extern bool IsHungAppWindow(IntPtr h);
  [DllImport("user32")] static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32")] static extern IntPtr GetWindow(IntPtr h, uint c);
  [DllImport("user32", SetLastError=true)] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
  public static List<string> All(uint id) {
    var o = new List<string>();
    EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == id) {
      var t = new StringBuilder(256); var c = new StringBuilder(256); GetWindowText(h,t,256); GetClassName(h,c,256);
      IntPtr r; bool answers = SendMessageTimeout(h,0,IntPtr.Zero,IntPtr.Zero,2,2000,out r) != IntPtr.Zero;
      o.Add(h+" class="+c+" title="+t+" visible="+IsWindowVisible(h)+" enabled="+IsWindowEnabled(h)+" hung="+IsHungAppWindow(h)+" answers="+answers+" owner="+GetWindow(h,4)); }
      return true; }, IntPtr.Zero);
    return o;
  }
}
'@
"--- $When : session $((Get-Process -Id $PID).SessionId), acm session $((Get-Process -Id $Id -EA 0).SessionId)"
[W]::All($Id)
Get-CimInstance Win32_Process -Filter "name='msedgewebview2.exe'" | ForEach-Object { "webview2 pid=$($_.ProcessId) parent=$($_.ParentProcessId)" }
