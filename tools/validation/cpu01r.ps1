param([int]$Duration = 60)
$ErrorActionPreference = 'Continue'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$evidence = Join-Path $root 'evidence'
New-Item -ItemType Directory -Force -Path $evidence | Out-Null
$report = [ordered]@{ started=(Get-Date).ToString('o'); identity=(whoami); tokenPrivileges=(whoami /priv | Out-String); nativeToken=$null; etw=$null; wpr=$null }
$native = @'
using System;
using System.Runtime.InteropServices;
public static class CpuObsToken {
 [StructLayout(LayoutKind.Sequential)] public struct LUID { public uint LowPart; public int HighPart; }
 [StructLayout(LayoutKind.Sequential)] public struct LUID_ATTR { public LUID Luid; public uint Attributes; }
 [StructLayout(LayoutKind.Sequential)] public struct TOKEN_PRIVILEGES { public uint Count; public LUID_ATTR Entry; }
 [StructLayout(LayoutKind.Sequential)] public struct TOKEN_ELEVATION { public uint Elevated; }
 [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
 [DllImport("kernel32.dll", SetLastError=true)] static extern void SetLastError(uint e);
 [DllImport("kernel32.dll", SetLastError=true)] static extern bool CloseHandle(IntPtr h);
 [DllImport("advapi32.dll", SetLastError=true)] static extern bool OpenProcessToken(IntPtr p,uint access,out IntPtr t);
 [DllImport("advapi32.dll", SetLastError=true)] static extern bool GetTokenInformation(IntPtr t,int cls,IntPtr b,int n,out int ret);
 [DllImport("advapi32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool LookupPrivilegeValue(string sys,string name,out LUID luid);
 [DllImport("advapi32.dll", SetLastError=true)] static extern bool AdjustTokenPrivileges(IntPtr t,bool disable,ref TOKEN_PRIVILEGES state,int len,IntPtr prev,IntPtr ret);
 public static object CheckAndEnable() {
  IntPtr tok; if(!OpenProcessToken(GetCurrentProcess(),0x28,out tok)) return new { error="OpenProcessToken", code=Marshal.GetLastWin32Error() };
  try { int er=0; var e=Marshal.AllocHGlobal(4); bool eq=GetTokenInformation(tok,20,e,4,out er); uint elevated=eq?(uint)Marshal.ReadInt32(e):0; Marshal.FreeHGlobal(e);
   int et=0,etr=0; var ep=Marshal.AllocHGlobal(4); bool etq=GetTokenInformation(tok,18,ep,4,out etr); if(etq) et=Marshal.ReadInt32(ep); Marshal.FreeHGlobal(ep);
   LUID luid; if(!LookupPrivilegeValue(null,"SeSystemProfilePrivilege",out luid)) return new { elevated, elevationType=et, error="LookupPrivilegeValueW", code=Marshal.GetLastWin32Error() };
   int need=0; GetTokenInformation(tok,3,IntPtr.Zero,0,out need); IntPtr buf=Marshal.AllocHGlobal(need); bool pq=GetTokenInformation(tok,3,buf,need,out need); bool present=false,enabled=false;
   if(pq){ uint count=(uint)Marshal.ReadInt32(buf); const int off=4; const int stride=12; for(int i=0;i<count;i++){var cur=(LUID_ATTR)Marshal.PtrToStructure(IntPtr.Add(buf,off+i*stride),typeof(LUID_ATTR)); if(cur.Luid.LowPart==luid.LowPart && cur.Luid.HighPart==luid.HighPart){present=true;enabled=(cur.Attributes&2)!=0;break;}} }
   Marshal.FreeHGlobal(buf); bool api=false; int last=0; if(present&&!enabled){var s=new TOKEN_PRIVILEGES{Count=1,Entry=new LUID_ATTR{Luid=luid,Attributes=2}}; SetLastError(0); api=AdjustTokenPrivileges(tok,false,ref s,0,IntPtr.Zero,IntPtr.Zero); last=Marshal.GetLastWin32Error();}
   int verifyNeed=0; GetTokenInformation(tok,3,IntPtr.Zero,0,out verifyNeed); IntPtr verify=Marshal.AllocHGlobal(verifyNeed); bool verifyOk=GetTokenInformation(tok,3,verify,verifyNeed,out verifyNeed); if(verifyOk){uint count=(uint)Marshal.ReadInt32(verify); for(int i=0;i<count;i++){var cur=(LUID_ATTR)Marshal.PtrToStructure(IntPtr.Add(verify,4+i*12),typeof(LUID_ATTR));if(cur.Luid.LowPart==luid.LowPart&&cur.Luid.HighPart==luid.HighPart){present=true;enabled=(cur.Attributes&2)!=0;break;}}} Marshal.FreeHGlobal(verify);
   return new {elevationQueryOk=eq,elevated,elevationTypeQueryOk=etq,elevationType=et,privilegesQueryOk=pq,privilegeVerificationOk=verifyOk,SeSystemProfilePrivilege=new{present,enabled,adjustApiReturn=api,adjustLastError=last,notAllAssigned=last==1300}};
  } finally { CloseHandle(tok); }
 }
}
'@
try { Add-Type -TypeDefinition $native -ErrorAction Stop; $report.nativeToken=[CpuObsToken]::CheckAndEnable() } catch { $report.nativeToken=@{error=$_.Exception.Message} }
$exe=Join-Path $root 'target\x86_64-pc-windows-msvc\release\cpuobserver.exe'
$report.executable=@{path=$exe;lastWriteTime=(Get-Item $exe -ErrorAction SilentlyContinue).LastWriteTime;sha256=(Get-FileHash $exe -ErrorAction SilentlyContinue).Hash}
if(Test-Path $exe){ $out=& $exe --headless --duration $Duration --stats-json 2>&1; $report.etw=($out | Out-String) } else { $report.etw="Executable missing: $exe" }
try { $wprout=& wpr.exe -start GeneralProfile -filemode 2>&1; $report.wprStart=($wprout|Out-String); if($LASTEXITCODE -eq 0){ Start-Sleep -Seconds 5; $stop=& wpr.exe -stop (Join-Path $evidence 'cpu01r-wpr.etl') 2>&1; $report.wpr=@{stopOutput=($stop|Out-String);exitCode=$LASTEXITCODE} } else {$report.wpr=@{startExitCode=$LASTEXITCODE}} } catch {$report.wpr=@{error=$_.Exception.Message}}
$report.finished=(Get-Date).ToString('o')
$report | ConvertTo-Json -Depth 12 | Set-Content -Encoding utf8 (Join-Path $evidence 'cpu01-validation.json')
Write-Output (Join-Path $evidence 'cpu01-validation.json')
