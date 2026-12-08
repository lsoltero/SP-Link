# clear-banner-text.ps1 -- leave the installer's top banner as a picture only.
#
#   clear-banner-text.ps1 <path to the .msi>
#
# WiX writes each inner page's title and description over the top banner
# (banner.wxs, banner.bmp). On the Starpath banner they cannot be read, so
# this empties them in the built .msi, with Windows Installer's own database
# API: on every dialog that has a BannerBitmap, each Text control that lies
# inside the banner gets no text, and is made transparent so that no blank
# box covers the picture. Nothing else changes: the Welcome and Finish pages
# have no banner, and the page bodies lie below it.
#
# Tauri 1.0.0-beta.8 has no way to change this text while it builds (WiX's
# text styles and strings come from WixUIExtension, and its bundler passes
# light no strings of ours), so .github/workflows/windows.yml runs this on the
# .msi after the build. It prints every row it changed, and then reads them
# back. Run it before any signing: it changes the file.
param([Parameter(Mandatory = $true)][string]$Msi)
$ErrorActionPreference = 'Stop'

# The Windows Installer COM object has no type library PowerShell can use:
# every call goes through InvokeMember.
function Call($obj, [string]$name, [object[]]$params = @()) {
    $obj.GetType().InvokeMember($name, 'InvokeMethod', $null, $obj, $params)
}
function Prop($obj, [string]$name, [object[]]$params = @()) {
    $obj.GetType().InvokeMember($name, 'GetProperty', $null, $obj, $params)
}
function SetProp($obj, [string]$name, [object[]]$params) {
    [void]$obj.GetType().InvokeMember($name, 'SetProperty', $null, $obj, $params)
}

# Windows Installer keeps the .msi open while any object from it (database, view,
# record) is alive, and PowerShell frees them only when it collects garbage:
# release each one, then collect, before opening the file again.
function Release($obj) {
    if ($null -ne $obj) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($obj) }
}
function Collect {
    [GC]::Collect(); [GC]::WaitForPendingFinalizers(); [GC]::Collect()
}

$TRANSPARENT = 0x10000   # msidbControlAttributesTransparent

function Get-Controls($db) {
    $view = Call $db 'OpenView' @('SELECT `Dialog_`, `Control`, `Type`, `Y`, `Height`, `Attributes`, `Text` FROM `Control`')
    [void](Call $view 'Execute')
    $rows = @()
    while ($null -ne ($r = Call $view 'Fetch')) {
        $rows += [pscustomobject]@{
            Dialog     = Prop $r 'StringData' @(1)
            Control    = Prop $r 'StringData' @(2)
            Type       = Prop $r 'StringData' @(3)
            Y          = Prop $r 'IntegerData' @(4)
            Height     = Prop $r 'IntegerData' @(5)
            Attributes = Prop $r 'IntegerData' @(6)
            Text       = Prop $r 'StringData' @(7)
        }
        Release $r
    }
    [void](Call $view 'Close')
    Release $view
    $rows
}

# The Text controls inside the banner, on every dialog that has one.
function Get-BannerText($rows) {
    foreach ($banner in ($rows | Where-Object { $_.Control -eq 'BannerBitmap' -and $_.Type -eq 'Bitmap' })) {
        $rows | Where-Object {
            $_.Dialog -eq $banner.Dialog -and $_.Type -eq 'Text' -and
            $_.Y -ge $banner.Y -and ($_.Y + $_.Height) -le ($banner.Y + $banner.Height)
        }
    }
}

$path = (Resolve-Path $Msi).Path
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = Call $installer 'OpenDatabase' @($path, 1)   # msiOpenDatabaseModeTransact

$targets = @(Get-BannerText (Get-Controls $db))
if ($targets.Count -eq 0) { throw "no Text controls inside a BannerBitmap in $path" }

$update = Call $db 'OpenView' @('UPDATE `Control` SET `Text` = ?, `Attributes` = ? WHERE `Dialog_` = ? AND `Control` = ?')
foreach ($t in $targets) {
    $rec = Call $installer 'CreateRecord' @(4)
    SetProp $rec 'StringData' @(1, '')
    SetProp $rec 'IntegerData' @(2, ($t.Attributes -bor $TRANSPARENT))
    SetProp $rec 'StringData' @(3, $t.Dialog)
    SetProp $rec 'StringData' @(4, $t.Control)
    [void](Call $update 'Execute' @($rec))
    Release $rec
    "cleared  {0,-16} {1,-16} y={2,-3} attributes {3} -> {4}  was: {5}" -f `
        $t.Dialog, $t.Control, $t.Y, $t.Attributes, ($t.Attributes -bor $TRANSPARENT), $t.Text
}
[void](Call $update 'Close')
[void](Call $db 'Commit')
Release $update
Release $db
Collect

# Read the file back: every one of them must now be empty and transparent.
$db = Call $installer 'OpenDatabase' @($path, 0)   # msiOpenDatabaseModeReadOnly
$after = @(Get-BannerText (Get-Controls $db))
Release $db
Release $installer
Collect
$left = @($after | Where-Object { $_.Text -ne '' -or -not ($_.Attributes -band $TRANSPARENT) })
if ($after.Count -ne $targets.Count -or $left.Count -gt 0) {
    $left | Format-Table Dialog, Control, Attributes, Text | Out-String | Write-Host
    throw 'the banner still has text after clearing it'
}
"ok: {0} banner text controls cleared on {1} dialogs" -f $targets.Count, @($targets.Dialog | Sort-Object -Unique).Count
