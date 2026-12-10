$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$packageRoot = Join-Path $env:TEMP 'cpuobserver-v1.0.0-final-check'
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
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool SetConsoleMode(IntPtr handle, uint mode);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool GetConsoleScreenBufferInfo(IntPtr handle, out BufferInfo info);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern void keybd_event(byte virtualKey, byte scanCode, uint flags, UIntPtr extraInfo);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool IsZoomed(IntPtr window);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll", SetLastError=true)] public static extern bool SetWindowPos(IntPtr window, IntPtr insertAfter, int x, int y, int width, int height, uint flags);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr GetConsoleWindow();
    [DllImport("user32.dll", SetLastError=true)] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left; public int Top; public int Right; public int Bottom; }
}
'@

function Get-TerminalSnapshot {
    $input = [CpuObserverTerminalState]::GetStdHandle(-10)
    $output = [CpuObserverTerminalState]::GetStdHandle(-11)
    [uint32]$inputMode = 0; [uint32]$outputMode = 0
    $inputOk = [CpuObserverTerminalState]::GetConsoleMode($input, [ref]$inputMode)
    $outputOk = [CpuObserverTerminalState]::GetConsoleMode($output, [ref]$outputMode)
    $buffer = New-Object CpuObserverTerminalState+BufferInfo
    $bufferOk = [CpuObserverTerminalState]::GetConsoleScreenBufferInfo($output, [ref]$buffer)
    [ordered]@{ window_handle=[CpuObserverTerminalState]::GetConsoleWindow().ToInt64(); input_mode_query_ok=$inputOk; input_mode=$inputMode; output_mode_query_ok=$outputOk; output_mode=$outputMode; screen_query_ok=$bufferOk; buffer_width=$buffer.Size.X; buffer_height=$buffer.Size.Y; window_left=$buffer.Window.Left; window_top=$buffer.Window.Top; window_right=$buffer.Window.Right; window_bottom=$buffer.Window.Bottom; window_width=$buffer.Window.Right-$buffer.Window.Left+1; window_height=$buffer.Window.Bottom-$buffer.Window.Top+1 }
}

function Send-TerminalKey([string]$key, [switch]$control) {
    $keys = @{
        'SPACE'=@{vk=0x20;char=' '}; 'H'=@{vk=0x48;char='h'}; 'E'=@{vk=0x45;char='e'}; 'C'=@{vk=0x43;char='c'}; 'A'=@{vk=0x41;char='a'}; 'M'=@{vk=0x4D;char='m'}; 'D'=@{vk=0x44;char='d'}; '+'=@{vk=0xBB;char='+'}; '-'=@{vk=0xBD;char='-'}; 'UP'=@{vk=0x26;char=[char]0}; 'DOWN'=@{vk=0x28;char=[char]0}; 'HOME'=@{vk=0x24;char=[char]0}; 'END'=@{vk=0x23;char=[char]0}; 'PGUP'=@{vk=0x21;char=[char]0}; 'PGDN'=@{vk=0x22;char=[char]0}; 'Q'=@{vk=0x51;char='q'}
    }
    $definition = $keys[$key]
    if ($null -eq $definition) { throw "Unsupported key: $key" }
    $window = [CpuObserverTerminalState]::GetConsoleWindow()
    if (-not [CpuObserverTerminalState]::SetForegroundWindow($window)) { throw 'Could not focus the native terminal for keyboard input.' }
    if ($control) { [CpuObserverTerminalState]::keybd_event(0x11,0,0,[UIntPtr]::Zero) }
    if ($key -eq '+') { [CpuObserverTerminalState]::keybd_event(0x10,0,0,[UIntPtr]::Zero) }
    [CpuObserverTerminalState]::keybd_event([byte]$definition.vk,0,0,[UIntPtr]::Zero)
    [CpuObserverTerminalState]::keybd_event([byte]$definition.vk,0,2,[UIntPtr]::Zero)
    if ($key -eq '+') { [CpuObserverTerminalState]::keybd_event(0x10,0,2,[UIntPtr]::Zero) }
    if ($control) { [CpuObserverTerminalState]::keybd_event(0x11,0,2,[UIntPtr]::Zero) }
    Start-Sleep -Milliseconds 250
    [ordered]@{key=$key; control=$control.IsPresent; sent=$true; timestamp=(Get-Date).ToString('o')}
}

function Invoke-TerminalResizeTest {
    $window=[CpuObserverTerminalState]::GetConsoleWindow()
    $before=Get-TerminalSnapshot
    $rect=New-Object CpuObserverTerminalState+Rect
    if (-not [CpuObserverTerminalState]::GetWindowRect($window,[ref]$rect)) { throw 'Could not inspect terminal window bounds.' }
    $wasMaximized=[CpuObserverTerminalState]::IsZoomed($window)
    if ($wasMaximized) { [CpuObserverTerminalState]::ShowWindow($window,9)|Out-Null; Start-Sleep -Milliseconds 250 }
    if (-not [CpuObserverTerminalState]::GetWindowRect($window,[ref]$rect)) { throw 'Could not inspect restored terminal bounds.' }
    $targetWidth=[Math]::Max(600,[int](($rect.Right-$rect.Left)*100/[Math]::Max(1,$before.window_width)))
    $targetHeight=[Math]::Max(400,[int](($rect.Bottom-$rect.Top)*42/[Math]::Max(1,$before.window_height)))
    if (-not [CpuObserverTerminalState]::SetWindowPos($window,[IntPtr]::Zero,$rect.Left,$rect.Top,$targetWidth,$targetHeight,0x14)) { throw 'Could not resize the native terminal window.' }
    Start-Sleep -Milliseconds 600
    $resized=Get-TerminalSnapshot
    if ($wasMaximized) { [CpuObserverTerminalState]::ShowWindow($window,3)|Out-Null }
    else { [CpuObserverTerminalState]::SetWindowPos($window,[IntPtr]::Zero,$rect.Left,$rect.Top,$rect.Right-$rect.Left,$rect.Bottom-$rect.Top,0x14)|Out-Null }
    Start-Sleep -Milliseconds 600
    $restored=Get-TerminalSnapshot
    if ($resized.window_width -ge $before.window_width -or $resized.window_height -ge $before.window_height) { throw 'Native terminal dimensions did not shrink during resize.' }
    if ($restored.window_width -ne $before.window_width -or $restored.window_height -ne $before.window_height) { throw 'Native terminal dimensions did not return to their original size.' }
    [ordered]@{before=$before;resized=$resized;restored=$restored;was_maximized=$wasMaximized;target_pixels=@{width=$targetWidth;height=$targetHeight}}
}

function Save-ReleaseScreenshot {
    Add-Type -AssemblyName System.Drawing
    $window = [CpuObserverTerminalState]::GetConsoleWindow()
    $rect = New-Object CpuObserverTerminalState+Rect
    if (-not [CpuObserverTerminalState]::GetWindowRect($window, [ref]$rect)) { throw 'Could not locate terminal window for screenshot.' }
    $width=$rect.Right-$rect.Left; $height=$rect.Bottom-$rect.Top
    $bitmap = New-Object System.Drawing.Bitmap($width, $height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try { $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size); $path=Join-Path $evidence 'cpu08-release-terminal.png'; $bitmap.Save($path,[System.Drawing.Imaging.ImageFormat]::Png); $path }
    finally { $graphics.Dispose(); $bitmap.Dispose() }
}

function Get-EtwSessionState {
    $listing = (& logman.exe query -ets 2>&1 | Out-String)
    [ordered]@{ cpuobserver_session_present=($listing -match 'CPU Observer ETW Session'); query_output=$listing }
}

function Save-PhaseEvidence([string]$name, $process, $before, $after) {
    $process.Refresh()
    $result=[ordered]@{ phase=$name; timestamp=(Get-Date).ToString('o'); pid=$process.Id; exit_code=$process.ExitCode; process_exited=$process.HasExited; console_before=$before; console_after=$after; console_input_mode_restored=($before.input_mode_query_ok -and $after.input_mode_query_ok -and $before.input_mode -eq $after.input_mode); console_output_mode_restored=($before.output_mode_query_ok -and $after.output_mode_query_ok -and $before.output_mode -eq $after.output_mode); terminal_window_available_after_exit=($after.window_handle -ne 0 -and $after.screen_query_ok); etw_session=(Get-EtwSessionState) }
    $result | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $evidence "cpu08-ui-$name.json")
    $result
}

try {
    $principal=[Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'UI validation console is not elevated.' }
    if (-not (Test-Path $observerPath) -or -not (Test-Path $workloadPath)) { throw 'Packaged observer or workload helper is missing.' }
    $expected='281c729c636cc753f3ff0d7396083e4b0b57c9d1c131f3ec9b7230791f099def'
    if ((Get-FileHash $observerPath -Algorithm SHA256).Hash.ToLowerInvariant() -ne $expected) { throw 'Packaged executable hash mismatch.' }
    $baseline=Get-TerminalSnapshot
    if ($baseline.input_mode_query_ok -and ($baseline.input_mode -band 7) -ne 7) {
        $restoredInputMode=[uint32]($baseline.input_mode -bor 7)
        if (-not [CpuObserverTerminalState]::SetConsoleMode([CpuObserverTerminalState]::GetStdHandle(-10),$restoredInputMode)) { throw 'Could not restore normal PowerShell input mode after prior test-driver interruption.' }
        $baseline=Get-TerminalSnapshot
    }
    $workloadLog=Join-Path $evidence 'cpu08-ui-workload.log'
    $workload=Start-Process -FilePath $workloadPath -ArgumentList @('--ephemeral-child','300') -WorkingDirectory $packageRoot -RedirectStandardOutput $workloadLog -PassThru -WindowStyle Hidden

    $before=Get-TerminalSnapshot
    $normal=Start-Process -FilePath $observerPath -ArgumentList @('--speed','fast') -NoNewWindow -PassThru
    [ordered]@{phase='normal-exit';pid=$normal.Id;started=(Get-Date).ToString('o');baseline=$baseline} | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-current.json')
    Start-Sleep -Seconds 3
    $interactions=[Collections.Generic.List[object]]::new()
    foreach ($key in @('H','H','SPACE','SPACE','E','C','A','M','D','D','+','-','UP','DOWN','PGUP','PGDN','HOME','END')) { $interactions.Add((Send-TerminalKey $key)) }
    $resizeTest=Invoke-TerminalResizeTest
    $finalImage=Save-ReleaseScreenshot
    $interactions.Add((Send-TerminalKey 'Q'))
    $normal.WaitForExit(); $normal.Refresh()
    $afterNormal=Get-TerminalSnapshot
    $normalResult=Save-PhaseEvidence 'normal-exit' $normal $before $afterNormal
    [ordered]@{source_revision=(git -C $repo rev-parse HEAD);executable_sha256=$expected;interactions=$interactions.ToArray();resize_test=$resizeTest;screenshot=$finalImage;normal_exit=$normalResult}|ConvertTo-Json -Depth 10|Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-interactions.json')

    $beforeCtrlC=Get-TerminalSnapshot
    $ctrlC=Start-Process -FilePath $observerPath -ArgumentList @('--speed','fast') -NoNewWindow -PassThru
    [ordered]@{phase='ctrl-c';pid=$ctrlC.Id;started=(Get-Date).ToString('o')} | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-current.json')
    Start-Sleep -Seconds 3
    $ctrlInput=Send-TerminalKey 'C' -Control
    if (-not $ctrlC.WaitForExit(15000)) { throw 'Ctrl+C did not close the native terminal app within 15 seconds.' }
    $ctrlC.Refresh()
    $afterCtrlC=Get-TerminalSnapshot
    $ctrlResult=Save-PhaseEvidence 'ctrl-c' $ctrlC $beforeCtrlC $afterCtrlC
    [ordered]@{input=$ctrlInput;ctrl_c_exit=$ctrlResult}|ConvertTo-Json -Depth 8|Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-ctrl-c-input.json')
    if (-not $workload.HasExited) { Stop-Process -Id $workload.Id -Force -ErrorAction SilentlyContinue }
    if (-not $normalResult.console_input_mode_restored -or -not $normalResult.console_output_mode_restored -or $normalResult.etw_session.cpuobserver_session_present) { throw 'Normal exit did not restore the terminal and clean up ETW.' }
    if (-not $ctrlResult.console_input_mode_restored -or -not $ctrlResult.console_output_mode_restored -or $ctrlResult.etw_session.cpuobserver_session_present) { throw 'Ctrl+C did not restore the terminal and clean up ETW.' }
    [ordered]@{status='PASS';source_revision=(git -C $repo rev-parse HEAD);executable_sha256=$expected;finished=(Get-Date).ToString('o')}|ConvertTo-Json|Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-complete.json')
} catch {
    $_ | Out-String | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu08-ui-error.txt')
    throw
}
