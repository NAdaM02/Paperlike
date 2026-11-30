$g = Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine.Contains('browser\gemini') -and -not $_.CommandLine.Contains('--type=') }
Get-NetTCPConnection -State Listen | Where-Object { $g.ProcessId -contains $_.OwningProcess } | Select-Object -First 1 -ExpandProperty LocalPort
