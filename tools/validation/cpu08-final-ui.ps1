$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$packageRoot = Join-Path $env:TEMP 'cpuobserver-v1.0.0-package-check'
$observerPath = Join-Path $packageRoot 'cpuobserver.exe'
$workloadPath = Join-Path $repo 'target\x86_64-pc-windows-msvc\release\cpuobserver_workload.exe'
$evidence = Join-Path $repo 'evidence'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CpuObserverTerminalState {
    [StructLayout(LayoutKind.Sequential)] public struct Coord { public short X; public short Y; }
    [StructLayout(LayoutKind.Sequential)] public struct SmallRect { public short Left; public short Top; public short Right; public short Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct BufferInfo { public Coord Size; public Coord Cursor; public ushort Attributes; public SmallRect Window; public Coord MaximumWindowSize; }
    [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr GetStdHandle(int nStdHandle);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool GetConsoleMode(IntPtr handle, out uint mode);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool GetConsoleScreenBufferInfo(IntPtr handle, out BufferInfo info);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr GetConsoleWindow();
}
'@

function Get-TerminalSnapshot {
    $input = [CpuObserverTerminalState]::GetStdHandle(-10)
    $output = [CpuObserverTerminalState]::GetStdHandle(-11)
    [uint32]$inputMode = 0
    [uint32]$outputMode = 0
    $inputOk = [CpuObserverTerminalState]::GetConsoleMode($input, [ref]$inputMode)
    $outputOk = [CpuObserverTerminalState]::GetConsoleMode($output, [ref]$outputMode)
    $buffer = New-Object CpuObserverTerminalState+BufferInfo
    $bufferOk = [CpuObserverTerminalState]::GetConsoleScreenBufferInfo($output, [ref]$buffer)
    [ordered]@{
        window_handle = [CpuObserverTerminalState]::GetConsoleWindow().ToInt64()
        input_mode_query_ok = $inputOk
        input_mode = $inputMode
        output_mode_query_ok = $outputOk
        output_mode = $outputMode
        screen_query_ok = $bufferOk
        buffer_width = $buffer.Size.X
        buffer_height = $buffer.Size.Y
        window_left = $buffer.Window.Left
        window_top = $buffer.Window.Top
        window_right = $buffer.Window.Right
        window_bottom = $buffer.Window.Bottom
        window_width = $buffer.Window.Right - $buffer.Window.Left + 1
        window_height = $buffer.Window.Bottom - $buffer.Window.Top + 1
    }
}

function Get-EtwSessionState {
    $listing = (& logman.exe query -ets 2>&1 | Out-String)
    [ordered]@{
        cpuobserver_session_present = ($listing -match 'CPU Observer ETW Session')
        query_output = $listing
    }
}

function Save-PhaseEvidence([string]$name, $process, $before, $after) {
    $process.Refresh()
    $etw = Get-EtwSessionState
    $result = [ordered]@{
        phase = $name
        timestamp = (Get-Date).ToString('o')
        pid = $process.Id
        exit_code = $process.ExitCode
        process_exited = $process.HasExited
        console_before = $before
        console_after = $after
        console_input_mode_restored = ($before.input_mode_query_ok -and $after.input_mode_query_ok -and $before.input_mode -eq $after.input_mode)
        console_output_mode_restored = ($before.output_mode_query_ok -and $after.output_mode_query_ok -and $before.output_mode -eq $after.output_mode)
        terminal_window_available_after_exit = ($after.window_handle -ne 0 -and $after.screen_query_ok)
        etw_session = $etw
    }
    $result | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $evidence "cpu08-ui-$name.json")
}

try {
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'UI validation console is not elevated.' }
    if (-not (Test-Path $observerPath) -or -not (Test-Path $workloadPath)) { throw 'Packaged observer or workload helper is missing.' }
    $expected = '8fef5c0f0003bef5f19935dc1844514b33c354ecb79addb8b5c6f03ec83f9847'
    if ((Get-FileHash $observerPath -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expected) { throw 'Packaged executable hash mismatch.' }
    $baseline = Get-TerminalSnapshot
    $workloadLog = Join-Path $evidence 'cpu08-ui-workload.log'
    $workload = Start-Process -FilePath $workloadPath -ArgumentList @('--ephemeral-child','300') -WorkingDirectory $packageRoot -RedirectStandardOutput $workloadLog -PassThru -WindowStyle Hidden

    $before = Get-TerminalSnapshot
    $normal = Start-Process -FilePath $observerPath -ArgumentList @('--speed','fast') -NoNewWindow -PassThru
    [ordered]@{phase='normal-exit';pid=$normal.Id;started=(Get-Date).ToString('o');baseline=$baseline} | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-current.json')
    $normal.WaitForExit()
    $afterNormal = Get-TerminalSnapshot
    Save-PhaseEvidence 'normal-exit' $normal $before $afterNormal
    Write-Host "CPU-08 normal exit recorded. Console restored: $((Get-Content (Join-Path $evidence 'cpu08-ui-normal-exit.json') -Raw | ConvertFrom-Json).terminal_input_mode_restored)"
    Read-Host 'Inspect the restored terminal, then press Enter to start the Ctrl+C check' | Out-Null

    $beforeCtrlC = Get-TerminalSnapshot
    $ctrlC = Start-Process -FilePath $observerPath -ArgumentList @('--speed','fast') -NoNewWindow -PassThru
    [ordered]@{phase='ctrl-c';pid=$ctrlC.Id;started=(Get-Date).ToString('o')} | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-current.json')
    $ctrlC.WaitForExit()
    $afterCtrlC = Get-TerminalSnapshot
    Save-PhaseEvidence 'ctrl-c' $ctrlC $beforeCtrlC $afterCtrlC
    Write-Host "CPU-08 Ctrl+C exit recorded. Console restored: $((Get-Content (Join-Path $evidence 'cpu08-ui-ctrl-c.json') -Raw | ConvertFrom-Json).terminal_input_mode_restored)"
    if (-not $workload.HasExited) { Stop-Process -Id $workload.Id -Force -ErrorAction SilentlyContinue }
    Write-Host 'CPU-08 UI checks complete. This PowerShell console is still active.'
    Read-Host 'Capture the restored terminal, then press Enter to close this test window' | Out-Null
} catch {
    $_ | Out-String | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-error.txt')
    throw
}
