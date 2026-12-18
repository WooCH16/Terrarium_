# 주어진 프로세스의 보이는 창을 통째로 찍는다(웹뷰 자식 창 포함). -CloseDialog면 대화상자(#32770)에 WM_CLOSE를 보낸다.
#   powershell -File capture.ps1 -ProcessId <pid> -Out <파일 머리> [-CloseDialog] [-Size <폭>x<높이>] [-Screen]
# -Screen: 창을 잠깐 맨 위에 올리고 창 안쪽 영역만 화면에서 읽는다(다른 창은 찍히지 않는다). PrintWindow는 크기를 바꾼
# WebView2를 검게 찍으므로 -Size와 함께 대조할 때 쓴다.
# 내가 띄운 시험 앱의 프로세스 번호만 넘긴다.
param([Parameter(Mandatory)][int]$ProcessId, [Parameter(Mandatory)][string]$Out, [switch]$CloseDialog, [string]$Size, [switch]$Screen)
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
public static class Windows {
    public delegate bool Each(IntPtr h, IntPtr p);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool EnumWindows(Each f, IntPtr p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref Point p);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int ht, uint flags);
    public static List<string> Capture(int pid, string head, bool close, int width, int height, bool screen) {
        SetProcessDPIAware();
        var found = new List<IntPtr>();
        EnumWindows((h, p) => { uint owner; GetWindowThreadProcessId(h, out owner); if (owner == pid && IsWindowVisible(h)) found.Add(h); return true; }, IntPtr.Zero);
        var lines = new List<string>();
        foreach (var h in found) {
            var name = new StringBuilder(256); GetClassName(h, name, 256);
            // 크기를 바꾸기 전에 거른다: 보이지 않는 도우미 창(이벤트용, 크기 0)을 키우면 검은 창이 생겨 그림을 덮는다
            Rect first; GetWindowRect(h, out first);
            if (first.R - first.L < 200 || first.B - first.T < 100) continue;
            // 두 앱의 창 크기를 같게 맞춘다(움직이지 않고, 초점을 뺏지 않는다)
            if (width > 0 && name.ToString() != "#32770") { SetWindowPos(h, IntPtr.Zero, 0, 0, width, height, 0x0002 | 0x0004 | 0x0010); System.Threading.Thread.Sleep(1500); }
            Rect r; GetWindowRect(h, out r);
            int w = r.R - r.L, ht = r.B - r.T;
            bool dialog = name.ToString() == "#32770";
            var file = head + (dialog ? "-dialog.png" : "-window.png");
            if (screen && !dialog) {
                // 왼쪽 위로 옮겨 작업 표시줄에 가리지 않게 하고 맨 위에 올린다
                SetWindowPos(h, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0010);
                System.Threading.Thread.Sleep(700);
                Rect c; GetClientRect(h, out c); var o = new Point(); ClientToScreen(h, ref o);
                using (var s = new Bitmap(c.R, c.B, PixelFormat.Format32bppArgb)) {
                    using (var g = Graphics.FromImage(s)) g.CopyFromScreen(o.X, o.Y, 0, 0, new Size(c.R, c.B));
                    s.Save(file, ImageFormat.Png);
                }
                SetWindowPos(h, new IntPtr(-2), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010);
                lines.Add("screen " + c.R + "x" + c.B + " " + file);
                continue;
            }
            using (var b = new Bitmap(w, ht, PixelFormat.Format32bppArgb))
            using (var g = Graphics.FromImage(b)) {
                var dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc);
                b.Save(file, ImageFormat.Png);
            }
            lines.Add((dialog ? "dialog " : "window ") + w + "x" + ht + " " + file);
            if (dialog && close) PostMessage(h, 0x0010, IntPtr.Zero, IntPtr.Zero);
        }
        return lines;
    }
}
'@
$wide, $high = 0, 0
if ($Size) { $wide, $high = [int[]]($Size -split "x") }
[Windows]::Capture($ProcessId, $Out, [bool]$CloseDialog, $wide, $high, [bool]$Screen)
