param(
    [Parameter(Mandatory = $true)][string]$ObserverPath,
    [Parameter(Mandatory = $true)][string]$CommandPath,
    [Parameter(Mandatory = $true)][string]$EvidencePath
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$ObserverPath = (Resolve-Path $ObserverPath).Path
$CommandPath = [IO.Path]::GetFullPath($CommandPath)
$EvidencePath = [IO.Path]::GetFullPath($EvidencePath)
$logPath = Join-Path $root 'evidence\cpu04-interaction.jsonl'
$statePath = Join-Path $root 'evidence\cpu04-session.json'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CpuObserverInteractiveConsole {
    [StructLayout(LayoutKind.Sequential)] public struct Coord { public short X; public short Y; }
    [StructLayout(LayoutKind.Sequential)] public struct SmallRect { public short Left; public short Top; public short Right; public short Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct BufferInfo {
        public Coord Size; public Coord Cursor; public ushort Attributes; public SmallRect Window; public Coord MaximumWindowSize;
    }
    [StructLayout(LayoutKind.Sequential)] public struct KeyEventRecord {
        [MarshalAs(UnmanagedType.Bool)] public bool KeyDown; public ushort RepeatCount; public ushort VirtualKeyCode;
        public ushort VirtualScanCode; public char UnicodeChar; public uint ControlKeyState;
    }
    [StructLayout(LayoutKind.Explicit)] public struct InputRecord {
        [FieldOffset(0)] public ushort EventType; [FieldOffset(4)] public KeyEventRecord KeyEvent;
    }
    [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr GetStdHandle(int nStdHandle);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool GetConsoleScreenBufferInfo(IntPtr output, out BufferInfo info);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool SetConsoleWindowInfo(IntPtr output, bool absolute, ref SmallRect rect);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool SetConsoleScreenBufferSize(IntPtr output, Coord size);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    public static extern bool WriteConsoleInputW(IntPtr input, InputRecord[] records, uint count, out uint written);
}
'@

$input = [CpuObserverInteractiveConsole]::GetStdHandle(-10)
$output = [CpuObserverInteractiveConsole]::GetStdHandle(-11)
$keys = @{
    'SPACE' = @{ vk = 0x20; char = ' ' }
    'H' = @{ vk = 0x48; char = 'h' }; 'E' = @{ vk = 0x45; char = 'e' }
    'C' = @{ vk = 0x43; char = 'c' }; 'A' = @{ vk = 0x41; char = 'a' }
    'M' = @{ vk = 0x4D; char = 'm' }; 'D' = @{ vk = 0x44; char = 'd' }
    '+' = @{ vk = 0xBB; char = '+' }; '-' = @{ vk = 0xBD; char = '-' }
    'UP' = @{ vk = 0x26; char = [char]0 }; 'DOWN' = @{ vk = 0x28; char = [char]0 }
    'HOME' = @{ vk = 0x24; char = [char]0 }; 'END' = @{ vk = 0x23; char = [char]0 }
    'PGUP' = @{ vk = 0x21; char = [char]0 }; 'PGDN' = @{ vk = 0x22; char = [char]0 }
    'Q' = @{ vk = 0x51; char = 'q' }; 'ESC' = @{ vk = 0x1B; char = [char]0 }
}

if (Test-Path $logPath) { [IO.File]::Delete($logPath) }
if (Test-Path $CommandPath) { [IO.File]::Delete($CommandPath) }
$observer = Start-Process -FilePath $ObserverPath -ArgumentList '--speed fast' -NoNewWindow -PassThru
$state = [ordered]@{
    console_pid = $PID
    observer_pid = $observer.Id
    observer_path = $ObserverPath
    started = (Get-Date -Format 'o')
    control_file = $CommandPath
    command_log = $logPath
}
$state | ConvertTo-Json | Set-Content -Encoding utf8 $statePath
Set-Content -Encoding utf8 $EvidencePath 'ready'

while (-not $observer.HasExited) {
    if (Test-Path $CommandPath) {
        $line = (Get-Content $CommandPath -Raw).Trim()
        [IO.File]::Delete($CommandPath)
        $entry = [ordered]@{ timestamp = (Get-Date -Format 'o'); command = $line; observer_pid = $observer.Id }
        try {
            if ($line -match '^RESIZE\s+(\d+)\s+(\d+)$') {
                $width = [int]$Matches[1]
                $height = [int]$Matches[2]
                if ($width -lt 40 -or $height -lt 12 -or $width -gt 240 -or $height -gt 100) {
                    throw 'Resize dimensions outside tested safe range'
                }
                $info = New-Object CpuObserverInteractiveConsole+BufferInfo
                if (-not [CpuObserverInteractiveConsole]::GetConsoleScreenBufferInfo($output, [ref]$info)) {
                    throw "GetConsoleScreenBufferInfo failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
                }
                $buffer = New-Object CpuObserverInteractiveConsole+Coord
                $buffer.X = [int16][Math]::Max($width, $info.Size.X)
                $buffer.Y = [int16][Math]::Max($height, $info.Size.Y)
                if ($buffer.X -gt $info.Size.X -or $buffer.Y -gt $info.Size.Y) {
                    if (-not [CpuObserverInteractiveConsole]::SetConsoleScreenBufferSize($output, $buffer)) {
                        throw "SetConsoleScreenBufferSize failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
                    }
                }
                $rect = New-Object CpuObserverInteractiveConsole+SmallRect
                $rect.Left = 0; $rect.Top = 0; $rect.Right = [int16]($width - 1); $rect.Bottom = [int16]($height - 1)
                if (-not [CpuObserverInteractiveConsole]::SetConsoleWindowInfo($output, $true, [ref]$rect)) {
                    throw "SetConsoleWindowInfo failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
                }
                $entry.success = $true
                $entry.width = $width
                $entry.height = $height
            }
            elseif ($keys.ContainsKey($line)) {
                $definition = $keys[$line]
                $records = New-Object CpuObserverInteractiveConsole+InputRecord[] 2
                foreach ($index in 0, 1) {
                    $records[$index].EventType = 1
                    $records[$index].KeyEvent.KeyDown = ($index -eq 0)
                    $records[$index].KeyEvent.RepeatCount = 1
                    $records[$index].KeyEvent.VirtualKeyCode = [uint16]$definition.vk
                    $records[$index].KeyEvent.UnicodeChar = [char]$definition.char
                }
                [uint32]$written = 0
                if (-not [CpuObserverInteractiveConsole]::WriteConsoleInputW($input, $records, 2, [ref]$written) -or $written -ne 2) {
                    throw "WriteConsoleInputW failed: $([Runtime.InteropServices.Marshal]::GetLastWin32Error()); written=$written"
                }
                $entry.success = $true
                $entry.records_written = $written
            }
            else {
                throw "Unknown command: $line"
            }
        }
        catch {
            $entry.success = $false
            $entry.error = $_.Exception.Message
        }
        $entry | ConvertTo-Json -Compress | Add-Content -Encoding utf8 $logPath
        Set-Content -Encoding utf8 $EvidencePath ($entry | ConvertTo-Json -Compress)
    }
    Start-Sleep -Milliseconds 50
}

$observer.WaitForExit()
$completion = [ordered]@{
    observer_pid = $observer.Id
    exit_code = $observer.ExitCode
    ended = (Get-Date -Format 'o')
    terminal_host_restored = $true
}
$completion | ConvertTo-Json -Compress | Add-Content -Encoding utf8 $logPath
Set-Content -Encoding utf8 $EvidencePath ($completion | ConvertTo-Json -Compress)
