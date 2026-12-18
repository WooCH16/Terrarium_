# 두 폴더의 같은 이름 화면 그림을 대조한다(docs/plan-rust-port.md "7단계 화면 비교 규칙").
#   powershell -File compare.ps1 <원본 폴더> <Rust 폴더> <차이 그림 폴더>
param([Parameter(Mandatory)][string]$Original, [Parameter(Mandatory)][string]$Port, [Parameter(Mandatory)][string]$Out)
Add-Type -AssemblyName System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class Shots {
    static byte[] Read(Bitmap b, int w, int h, out int stride) {
        var d = b.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        stride = d.Stride;
        var bytes = new byte[stride * h];
        Marshal.Copy(d.Scan0, bytes, 0, bytes.Length);
        b.UnlockBits(d);
        return bytes;
    }
    // 다른 점의 비율(겹치는 크기 안에서). 다른 점은 붉게 칠해 diff에 남긴다.
    public static double Diff(string a, string b, string diff) {
        using (var x = new Bitmap(a)) using (var y = new Bitmap(b)) {
            int w = Math.Min(x.Width, y.Width), h = Math.Min(x.Height, y.Height), sx, sy;
            byte[] p = Read(x, w, h, out sx), q = Read(y, w, h, out sy);
            long n = 0;
            var o = new byte[p.Length];
            for (int row = 0; row < h; row++)
                for (int col = 0; col < w; col++) {
                    int i = row * sx + col * 4, j = row * sy + col * 4;
                    bool other = Math.Abs(p[i] - q[j]) > 16 || Math.Abs(p[i + 1] - q[j + 1]) > 16 || Math.Abs(p[i + 2] - q[j + 2]) > 16;
                    if (other) { n++; o[i] = 0; o[i + 1] = 0; o[i + 2] = 255; }
                    else { o[i] = (byte)(q[j] / 2); o[i + 1] = (byte)(q[j + 1] / 2); o[i + 2] = (byte)(q[j + 2] / 2); }
                    o[i + 3] = 255;
                }
            using (var r = new Bitmap(w, h, PixelFormat.Format32bppArgb)) {
                var d = r.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format32bppArgb);
                Marshal.Copy(o, 0, d.Scan0, d.Stride * h);
                r.UnlockBits(d);
                r.Save(diff, ImageFormat.Png);
            }
            return (double)n / (w * (double)h);
        }
    }
}
'@
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($file in Get-ChildItem $Original -Filter *.png) {
    $other = Join-Path $Port $file.Name
    if (-not (Test-Path $other)) { "{0}: Rust 쪽에 없음" -f $file.Name; continue }
    $a = [Drawing.Image]::FromFile($file.FullName); $b = [Drawing.Image]::FromFile($other)
    $sizes = "{0}x{1} / {2}x{3}" -f $a.Width, $a.Height, $b.Width, $b.Height
    $a.Dispose(); $b.Dispose()
    "{0}: {1}, 다른 점 {2:P3}" -f $file.Name, $sizes, [Shots]::Diff($file.FullName, $other, (Join-Path (Resolve-Path $Out) $file.Name))
}
