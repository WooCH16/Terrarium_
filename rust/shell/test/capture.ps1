# 주어진 프로세스의 보이는 창을 통째로 찍는다(웹뷰 자식 창 포함). -CloseDialog면 대화상자(#32770)에 WM_CLOSE를 보낸다.
#   powershell -File capture.ps1 -ProcessId <pid> -Out <파일 머리> [-CloseDialog]
# 내가 띄운 시험 앱의 프로세스 번호만 넘긴다.
param([Parameter(Mandatory)][int]$ProcessId, [Parameter(Mandatory)][string]$Out, [switch]$CloseDialog)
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
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    public static List<string> Capture(int pid, string head, bool close) {
        SetProcessDPIAware();
        var found = new List<IntPtr>();
        EnumWindows((h, p) => { uint owner; GetWindowThreadProcessId(h, out owner); if (owner == pid && IsWindowVisible(h)) found.Add(h); return true; }, IntPtr.Zero);
        var lines = new List<string>();
        foreach (var h in found) {
            var name = new StringBuilder(256); GetClassName(h, name, 256);
            Rect r; GetWindowRect(h, out r);
            int w = r.R - r.L, ht = r.B - r.T;
            if (w < 50 || ht < 50) continue;
            bool dialog = name.ToString() == "#32770";
            var file = head + (dialog ? "-dialog.png" : "-window.png");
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
[Windows]::Capture($ProcessId, $Out, [bool]$CloseDialog)
