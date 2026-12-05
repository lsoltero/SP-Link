# winusb.ps1 -- switch a TI-Nspire to Microsoft's WinUSB driver, or back to TI's.
#
# driver.rs runs this as administrator (one Windows prompt), in Windows' own PowerShell, which
# is native on Intel and ARM alike (SP-Link itself is an Intel program, emulated on ARM).
# __PID__ and __MODE__ are filled in first. Exit codes: 0 done, 2 no such calculator plugged in,
# 4 Windows refused the driver (or the restart), 5 installed but not in use yet, 9 anything else. Each step is
# added to SP-Link's log. Never logs a device instance ID: it holds the calculator's serial.
#
#   install  Give every plugged-in calculator with this USB ID Microsoft's generic "WinUsb
#            Device" driver from C:\Windows\INF\winusb.inf (Microsoft-signed, part of Windows),
#            as Device Manager's Update driver > Let me pick > Universal Serial Bus devices >
#            WinUsb Device does. The driver list is built on a device set with no class, so the
#            WinUSB model is offered even while TI's driver (another class) has the calculator,
#            and TI's driver package stays on the PC.
#   restart  Restart the calculator's USB connection (pnputil /restart-device), as unplugging it
#            and plugging it back in would: it then starts a new session.
#   restore  Remove the calculator's device entry and have Windows look for drivers again: it
#            picks its best match, TI's driver if it is on the PC. Also deletes the libwdi
#            packages SP-Link 1.0.0 installed.

$ErrorActionPreference = 'Stop'
$tiPid = '__PID__'
$mode = '__MODE__'
$log = Join-Path $env:LOCALAPPDATA 'SP-Link\sp-link.log'
function L($m) {
  try { Add-Content -Path $log -Value ('{0:yyyy-MM-dd HH:mm:ss.fff}Z winusb {1}: {2}' -f (Get-Date).ToUniversalTime(), $mode, $m) } catch {}
}

try {
  L ("PID $tiPid, PowerShell 64-bit $([Environment]::Is64BitProcess), " + $env:PROCESSOR_ARCHITECTURE)
  $devs = @(Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -like "USB\VID_0451&PID_$tiPid\*" })
  function Service($id) { (Get-PnpDeviceProperty -InstanceId $id -KeyName DEVPKEY_Device_Service).Data }

  if ($mode -eq 'restore') {
    foreach ($d in $devs) {
      pnputil /remove-device $d.InstanceId | Out-Null
      L "removed the calculator's device entry (pnputil $LASTEXITCODE)"
    }
    $wdi = @(Get-ChildItem "$env:windir\INF\oem*.inf" | Where-Object {
      $t = Get-Content -Raw $_.FullName; $t -match 'pete@akeo\.ie' -and $t -match "VID_0451&PID_$tiPid" })
    foreach ($f in $wdi) {
      pnputil /delete-driver $f.Name /uninstall /force | Out-Null
      L "deleted libwdi package $($f.Name) (pnputil $LASTEXITCODE)"
    }
    pnputil /scan-devices | Out-Null
    L "scanned for devices (pnputil $LASTEXITCODE)"
    exit 0
  }

  if ($devs.Count -eq 0) { L 'no such calculator plugged in'; exit 2 }

  if ($mode -eq 'restart') {
    foreach ($d in $devs) {
      pnputil /restart-device $d.InstanceId | Out-Null
      L "restarted the calculator (pnputil $LASTEXITCODE)"
      if ($LASTEXITCODE -ne 0) { exit 4 }
    }
    exit 0
  }

  Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class SpWinUsb {
  [StructLayout(LayoutKind.Sequential)]
  struct DevInfo { public int Size; public Guid ClassGuid; public int DevInst; public IntPtr Reserved; }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct InstallParams {
    public int Size; public int Flags; public int FlagsEx; public IntPtr Parent; public IntPtr MsgHandler;
    public IntPtr MsgContext; public IntPtr FileQueue; public IntPtr ClassReserved; public int Reserved;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string DriverPath;
  }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct DrvInfo {
    public int Size; public int DriverType; public IntPtr Reserved;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Description;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string MfgName;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string ProviderName;
    public int DateLow; public int DateHigh; public long DriverVersion;
  }
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  struct DrvDetail {
    public int Size; public int InstallDateLow; public int InstallDateHigh;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string SectionName;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string InfFileName;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string DrvDescription;
    // ULONG_PTR: 8 bytes on 64-bit Windows, so the struct is 1584 bytes, HardwareID at 1576.
    public IntPtr CompatIDsOffset; public IntPtr CompatIDsLength;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 1)] public string HardwareID;
  }
  const int DI_ENUMSINGLEINF = 0x10000, DI_QUIETINSTALL = 0x800000, DI_FLAGSEX_ALLOWEXCLUDEDDRVS = 0x800;
  const int SPDIT_CLASSDRIVER = 1, DIOD_INHERIT_CLASSDRVS = 2;
  [DllImport("setupapi.dll", SetLastError = true)]
  static extern IntPtr SetupDiCreateDeviceInfoList(IntPtr classGuid, IntPtr parent);
  [DllImport("setupapi.dll", SetLastError = true)]
  static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiGetDeviceInstallParamsW(IntPtr set, IntPtr dev, ref InstallParams p);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiSetDeviceInstallParamsW(IntPtr set, IntPtr dev, ref InstallParams p);
  [DllImport("setupapi.dll", SetLastError = true)]
  static extern bool SetupDiBuildDriverInfoList(IntPtr set, IntPtr dev, int type);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiOpenDeviceInfoW(IntPtr set, string id, IntPtr parent, int flags, ref DevInfo dev);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiEnumDriverInfoW(IntPtr set, ref DevInfo dev, int type, int index, ref DrvInfo drv);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiGetDriverInfoDetailW(IntPtr set, ref DevInfo dev, ref DrvInfo drv, IntPtr buf, int size, out int needed);
  [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool SetupDiSetSelectedDriverW(IntPtr set, ref DevInfo dev, ref DrvInfo drv);
  [DllImport("newdev.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  static extern bool DiInstallDevice(IntPtr parent, IntPtr set, ref DevInfo dev, ref DrvInfo drv, int flags, out bool reboot);
  [DllImport("kernel32.dll")]
  static extern IntPtr GetCurrentProcess();
  [DllImport("kernel32.dll")]
  static extern bool GetProcessInformation(IntPtr process, int infoClass, out long info, int size);

  // What this process runs as: 0xAA64 native ARM64, 0x8664 x64 (emulated, on an ARM PC), from
  // GetProcessInformation(ProcessMachineTypeInfo), which Windows 11 has; else "unknown".
  public static string Machine() {
    try {
      long info;
      if (GetProcessInformation(GetCurrentProcess(), 9, out info, 8)) return "0x" + (info & 0xFFFF).ToString("X4");
    } catch (Exception) { }
    return "unknown";
  }

  // The driver models found, for the log: "description [hardware ID]; ...".
  public static string Models = "";

  // The structs' sizes as .NET lays them out, which must match Windows' 64-bit ones
  // (SP_DEVINFO_DATA, SP_DEVINSTALL_PARAMS_W, SP_DRVINFO_DATA_V2_W, SP_DRVINFO_DETAIL_DATA_W and
  // its HardwareID): "32,584,1568,1584,1576". The Windows build checks it.
  public static string Sizes() {
    return Marshal.SizeOf(typeof(DevInfo)) + "," + Marshal.SizeOf(typeof(InstallParams)) + "," +
      Marshal.SizeOf(typeof(DrvInfo)) + "," + Marshal.SizeOf(typeof(DrvDetail)) + "," +
      Marshal.OffsetOf(typeof(DrvDetail), "HardwareID");
  }

  static string Fail(string step) { return step + " failed, Windows error " + Marshal.GetLastWin32Error(); }

  // The first hardware ID of a driver-list entry, or "?<Windows error>".
  static string HardwareId(IntPtr set, ref DevInfo dev, ref DrvInfo drv) {
    int needed;
    SetupDiGetDriverInfoDetailW(set, ref dev, ref drv, IntPtr.Zero, 0, out needed);
    if (needed <= 0) return "?" + Marshal.GetLastWin32Error();
    IntPtr buf = Marshal.AllocHGlobal(needed);
    try {
      Marshal.WriteInt32(buf, Marshal.SizeOf(typeof(DrvDetail)));
      if (!SetupDiGetDriverInfoDetailW(set, ref dev, ref drv, buf, needed, out needed)) return "?" + Marshal.GetLastWin32Error();
      return Marshal.PtrToStringUni(new IntPtr(buf.ToInt64() + Marshal.OffsetOf(typeof(DrvDetail), "HardwareID").ToInt64()));
    } finally { Marshal.FreeHGlobal(buf); }
  }

  // Install winusb.inf's generic model on the device. Null when done, else what failed.
  public static string Install(string instanceId, string winusbInf) {
    IntPtr set = SetupDiCreateDeviceInfoList(IntPtr.Zero, IntPtr.Zero);
    if (set == new IntPtr(-1)) return Fail("SetupDiCreateDeviceInfoList");
    try {
      InstallParams p = new InstallParams();
      p.Size = Marshal.SizeOf(p);
      if (!SetupDiGetDeviceInstallParamsW(set, IntPtr.Zero, ref p)) return Fail("SetupDiGetDeviceInstallParams");
      p.Flags |= DI_ENUMSINGLEINF | DI_QUIETINSTALL;
      p.FlagsEx |= DI_FLAGSEX_ALLOWEXCLUDEDDRVS;
      p.DriverPath = winusbInf;
      if (!SetupDiSetDeviceInstallParamsW(set, IntPtr.Zero, ref p)) return Fail("SetupDiSetDeviceInstallParams");
      if (!SetupDiBuildDriverInfoList(set, IntPtr.Zero, SPDIT_CLASSDRIVER)) return Fail("SetupDiBuildDriverInfoList");
      DevInfo dev = new DevInfo();
      dev.Size = Marshal.SizeOf(dev);
      if (!SetupDiOpenDeviceInfoW(set, instanceId, IntPtr.Zero, DIOD_INHERIT_CLASSDRVS, ref dev)) return Fail("SetupDiOpenDeviceInfo");
      DrvInfo drv = new DrvInfo();
      drv.Size = Marshal.SizeOf(drv);
      Models = "";
      // The model whose hardware ID is USB\MS_COMP_WINUSB; failing that (an ID that can't be
      // read), the one whose name says WinUsb.
      int pick = -1;
      for (int i = 0; SetupDiEnumDriverInfoW(set, ref dev, SPDIT_CLASSDRIVER, i, ref drv); i++) {
        string hw = HardwareId(set, ref dev, ref drv);
        Models += drv.Description + " [" + hw + "]; ";
        if (string.Equals(hw, "USB\\MS_COMP_WINUSB", StringComparison.OrdinalIgnoreCase)) { pick = i; break; }
        if (pick < 0 && hw.StartsWith("?") && drv.Description.IndexOf("WinUsb", StringComparison.OrdinalIgnoreCase) >= 0) pick = i;
      }
      if (pick >= 0 && SetupDiEnumDriverInfoW(set, ref dev, SPDIT_CLASSDRIVER, pick, ref drv)) {
        if (!SetupDiSetSelectedDriverW(set, ref dev, ref drv)) return Fail("SetupDiSetSelectedDriver");
        bool reboot;
        if (!DiInstallDevice(IntPtr.Zero, set, ref dev, ref drv, 0, out reboot)) return Fail("DiInstallDevice");
        return null;
      }
      return "no USB\\MS_COMP_WINUSB model in " + winusbInf + " (Windows error " + Marshal.GetLastWin32Error() + ")";
    } finally { SetupDiDestroyDeviceInfoList(set); }
  }
}
'@

  L "runs as $([SpWinUsb]::Machine()), struct sizes $([SpWinUsb]::Sizes())"
  $inf = Join-Path ([Environment]::GetFolderPath('Windows')) 'INF\winusb.inf'
  $rc = 0
  foreach ($d in $devs) {
    if ((Service $d.InstanceId) -eq 'WinUSB') { L 'already on WinUSB'; continue }
    $why = [SpWinUsb]::Install($d.InstanceId, $inf)
    L "models in winusb.inf: $([SpWinUsb]::Models)"
    if ($why) { L "install failed: $why"; $rc = 4; continue }
    $svc = ''
    for ($i = 0; $i -lt 30 -and $svc -ne 'WinUSB'; $i++) { Start-Sleep -Seconds 1; $svc = Service $d.InstanceId }
    L "installed; the calculator's driver is now $svc"
    if ($svc -ne 'WinUSB') { $rc = 5 }
  }
  exit $rc
} catch {
  L "error: $($_.Exception.Message)"
  exit 9
}
