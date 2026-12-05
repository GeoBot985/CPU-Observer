param(
    [Parameter(Mandatory = $true)][int]$TargetPid,
    [Parameter(Mandatory = $true)][string]$Key
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$resultPath = Join-Path $root 'evidence\cpu04-input-helper.json'

try {
    $target = Get-Process -Id $TargetPid
    if ($target.ProcessName -ne 'cpuobserver' -or -not $target.MainWindowHandle) {
        throw "PID $TargetPid is not a CPU Observer window"
    }
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CpuObserverConsoleInput {
    [StructLayout(LayoutKind.Sequential)]
    public struct KeyEventRecord {
        [MarshalAs(UnmanagedType.Bool)] public bool KeyDown;
        public ushort RepeatCount;
        public ushort VirtualKeyCode;
        public ushort VirtualScanCode;
        public char UnicodeChar;
        public uint ControlKeyState;
    }
    [StructLayout(LayoutKind.Explicit)]
    public struct InputRecord {
        [FieldOffset(0)] public ushort EventType;
        [FieldOffset(4)] public KeyEventRecord KeyEvent;
    }
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool AttachConsole(uint processId);
    [DllImport("kernel32.dll", SetLastError=true)] public static extern bool FreeConsole();
    [DllImport("kernel32.dll", SetLastError=true)] public static extern IntPtr GetStdHandle(int standardHandle);
    [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
    public static extern bool WriteConsoleInputW(IntPtr input, InputRecord[] records, uint count, out uint written);
}
'@
    $keys = @{
        '{SPACE}' = @{ vk = 0x20; char = ' ' }
        'h' = @{ vk = 0x48; char = 'h' }; 'e' = @{ vk = 0x45; char = 'e' }
        'c' = @{ vk = 0x43; char = 'c' }; 'a' = @{ vk = 0x41; char = 'a' }
        'm' = @{ vk = 0x4D; char = 'm' }; 'd' = @{ vk = 0x44; char = 'd' }
        '+' = @{ vk = 0xBB; char = '+' }; '-' = @{ vk = 0xBD; char = '-' }
        '{UP}' = @{ vk = 0x26; char = [char]0 }; '{DOWN}' = @{ vk = 0x28; char = [char]0 }
        '{HOME}' = @{ vk = 0x24; char = [char]0 }; '{END}' = @{ vk = 0x23; char = [char]0 }
        '{PGUP}' = @{ vk = 0x21; char = [char]0 }; '{PGDN}' = @{ vk = 0x22; char = [char]0 }
        'q' = @{ vk = 0x51; char = 'q' }; '{ESC}' = @{ vk = 0x1B; char = [char]0 }
    }
    if (-not $keys.ContainsKey($Key)) { throw "Unsupported test key: $Key" }
    [CpuObserverConsoleInput]::FreeConsole() | Out-Null
    if (-not [CpuObserverConsoleInput]::AttachConsole([uint32]$TargetPid)) {
        throw "AttachConsole failed with Windows error $([Runtime.InteropServices.Marshal]::GetLastWin32Error())"
    }
    try {
        $input = [CpuObserverConsoleInput]::GetStdHandle(-10)
        $record = New-Object CpuObserverConsoleInput+InputRecord[] 2
        $definition = $keys[$Key]
        foreach ($index in 0, 1) {
            $record[$index].EventType = 1
            $record[$index].KeyEvent.KeyDown = ($index -eq 0)
            $record[$index].KeyEvent.RepeatCount = 1
            $record[$index].KeyEvent.VirtualKeyCode = [uint16]$definition.vk
            $record[$index].KeyEvent.UnicodeChar = [char]$definition.char
        }
        [uint32]$written = 0
        if (-not [CpuObserverConsoleInput]::WriteConsoleInputW($input, $record, 2, [ref]$written) -or $written -ne 2) {
            throw "WriteConsoleInputW failed with Windows error $([Runtime.InteropServices.Marshal]::GetLastWin32Error()); records written=$written"
        }
    }
    finally {
        [CpuObserverConsoleInput]::FreeConsole() | Out-Null
    }
    $result = [ordered]@{
        target_pid = $TargetPid
        target_title = $target.MainWindowTitle
        key = $Key
        sent = $true
        timestamp = (Get-Date -Format 'o')
    }
    $result | ConvertTo-Json | Set-Content -Encoding utf8 $resultPath
    exit 0
}
catch {
    [ordered]@{
        target_pid = $TargetPid
        key = $Key
        sent = $false
        error = $_.Exception.Message
        timestamp = (Get-Date -Format 'o')
    } | ConvertTo-Json | Set-Content -Encoding utf8 $resultPath
    exit 1
}
