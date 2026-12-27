# 프로그램 하나를 여러 번 띄워 최대 작업 집합(PeakWorkingSet) 메모리의 중앙값을 낸다. Windows 전용.
# 쓰임: powershell -File scripts/bench/peak-memory.ps1 -Exe <실행 파일> -ArgumentList <인자 문자열> [-InputText <표준입력>] [-Runs 15]
# 짧게 사는 프로세스는 끝난 뒤 값을 읽을 수 없어, 도는 동안 계속 읽어 가장 큰 값을 쓴다(커널이 쌓아 둔 최대값이라 읽는 순간만 맞으면 된다).
param(
  [Parameter(Mandatory = $true)][string]$Exe,
  [string]$ArgumentList = '',
  [string]$InputText = '',
  [int]$Runs = 15
)
$peaks = @()
for ($i = 0; $i -lt $Runs; $i++) {
  $psi = New-Object System.Diagnostics.ProcessStartInfo
  $psi.FileName = $Exe
  $psi.Arguments = $ArgumentList
  $psi.UseShellExecute = $false
  $psi.RedirectStandardInput = $true
  $psi.RedirectStandardOutput = $true
  $psi.RedirectStandardError = $true
  $psi.CreateNoWindow = $true
  $p = [System.Diagnostics.Process]::Start($psi)
  # 출력은 도는 동안 읽는다. 파이프가 차면 프로그램이 쓰기에서 멈춰 끝나지 않는다
  $out = $p.StandardOutput.ReadToEndAsync()
  $err = $p.StandardError.ReadToEndAsync()
  $p.StandardInput.Write($InputText)
  $p.StandardInput.Close()
  $max = 0
  while (-not $p.HasExited) {
    try { $p.Refresh(); if ($p.PeakWorkingSet64 -gt $max) { $max = $p.PeakWorkingSet64 } } catch { }
  }
  $null = $out.Result
  $null = $err.Result
  $peaks += $max
}
$sorted = $peaks | Sort-Object
[pscustomobject]@{
  runs = $Runs
  medianMB = [math]::Round($sorted[[int]($sorted.Count / 2)] / 1MB, 1)
  maxMB = [math]::Round($sorted[-1] / 1MB, 1)
  minMB = [math]::Round($sorted[0] / 1MB, 1)
} | ConvertTo-Json -Compress
