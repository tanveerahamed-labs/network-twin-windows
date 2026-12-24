# Read only the window created by this test in a disposable Windows VM.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$stage=$env:NTW_STAGE
$root="C:\ntw-$stage-verified"
$base=$env:NTW_APP_ROOT
$spot=$env:NTW_QA_ROOT
if ($env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:GITHUB_REPOSITORY_ID -cne '1509603043' -or
    $env:RUNNER_OS -cne 'Windows' -or $stage -cnotmatch '^S[1-4]$' -or $env:NTW_UI_JOB -notmatch '^\d+$' -or
    $spot -cne "$root\e\$env:NTW_MODE" -or !($base.StartsWith("$root\t\pairs\") -or $base.StartsWith("$root\software\")) -or
    ![Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    throw 'An interactive test-only Windows host is required.'
}
function Get-ModuleSha([string]$FilePath) {
 $algo=[Security.Cryptography.SHA256]::Create()
 $inputFile=[System.IO.File]::OpenRead($FilePath)
 try { return [BitConverter]::ToString($algo.ComputeHash($inputFile)).Replace('-','').ToLowerInvariant() }
 finally { $inputFile.Dispose(); $algo.Dispose() }
}
function Write-View($record) { [Console]::WriteLine('VIEW '+($record|ConvertTo-Json -Depth 6 -Compress)) }
Add-Type -AssemblyName UIAutomationTypes,UIAutomationClient,WindowsBase,System.Windows.Forms,System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class TestWindow {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int cmd);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
}
'@
$exe=Join-Path $base 'NetworkTwin.exe'
$trial=New-Object Diagnostics.ProcessStartInfo
$trial.FileName=$exe
$trial.WorkingDirectory=$spot
$trial.UseShellExecute=$false
$trial.RedirectStandardOutput=$true
$trial.RedirectStandardError=$true
$proc=[Diagnostics.Process]::Start($trial)
$errors=$proc.StandardError.ReadToEndAsync()
$out=$proc.StandardOutput.ReadToEndAsync()
try {
 $until=[datetime]::UtcNow.AddSeconds(26)
 do {
   Start-Sleep -Milliseconds 200
   $proc.Refresh()
   if ($proc.HasExited) {break}
   $window=$proc.MainWindowHandle
 } while ($window -eq [IntPtr]::Zero -and [datetime]::UtcNow -lt $until)
 if ($proc.HasExited) {
    Write-View ([ordered]@{mode=$env:NTW_MODE; status='exited'; code=$proc.ExitCode; error=($errors.Result -split '\r?\n'|Select-Object -First 4) -join ' '})
    return
 }
 if($window -eq [IntPtr]::Zero){Write-View @{mode=$env:NTW_MODE;status='no-window'};return}
 $null=[TestWindow]::ShowWindowAsync($window,3)
 Start-Sleep -Milliseconds 500
 $null=[TestWindow]::SetForegroundWindow($window)
 $node=[System.Windows.Automation.AutomationElement]::FromHandle($window)
 if($node.Current.ProcessId -ne $proc.Id){ throw 'Different app' }
 $a=[Windows.Forms.SystemInformation]::VirtualScreen
 $screen=[ordered]@{mode=$env:NTW_MODE; status='window'; screen=@($a.Width,$a.Height)
     name=$node.Current.Name; dpi=[TestWindow]::GetDpiForWindow($window)
     active=([TestWindow]::GetForegroundWindow() -eq $window); session=$proc.SessionId
     renderer=@($proc.Modules|Where-Object { $_.ModuleName -in @('opengl32.dll','libgallium_wgl.dll') }|ForEach-Object {[ordered]@{name=$_.ModuleName;location=($_.FileName.StartsWith("$base\"));sha=(Get-ModuleSha $_.FileName)}})}
 Write-View $screen
 $keys=@('','{TAB}','{TAB}','^2','^3','^4','^1')
 if($stage -ne 'S1'){$keys=@('','{TAB}','{TAB}','{TAB}','{TAB}','+{TAB}')}
 for ($i=0;$i -lt $keys.Count;$i++) {
   Start-Sleep -Milliseconds 1500
   $proc.Refresh()
   if ($proc.HasExited) { Write-View @{mode=$env:NTW_MODE; status='exit-after-window';code=$proc.ExitCode}; return }
   if ($i -gt 0 -and [TestWindow]::GetForegroundWindow() -eq $window){
      [Windows.Forms.SendKeys]::SendWait($keys[$i]);Start-Sleep -Milliseconds 620
   }
   $nodes=@($node.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition))
   $texts=@()
   foreach ($elem in $nodes){
     try{
      $item=$elem.Current
      $label=([string]$item.Name -replace '\s+',' ').Trim()
      if ($label.Length -gt 96){$label=$label.Substring(0,96)}
      $b=$item.BoundingRectangle
      $rect=if ($b.IsEmpty){@()}else{@([int]$b.Left,[int]$b.Top,[int]$b.Width,[int]$b.Height)}
      $texts+=[ordered]@{rect=$rect;active=$item.IsEnabled;role=$item.ControlType.ProgrammaticName.Split('.')[-1];name=$label;tab=$item.IsKeyboardFocusable;focus=$item.HasKeyboardFocus;off=$item.IsOffscreen}
     }catch [Windows.Automation.ElementNotAvailableException]{}
   }
   $focus=@($texts|Where-Object {$_.focus})
   Write-View ([ordered]@{status='tree';mode=$env:NTW_MODE;iteration=$i;sent=$keys[$i];foreground=([TestWindow]::GetForegroundWindow() -eq $window);count=$texts.Count;focus=$focus;focusable=@($texts|Where-Object {$_.tab}).Count})
   if($i -eq 0 -or $i -ge 3) {
    for($j=0;$j -lt [Math]::Min(160,$texts.Count);$j+=12) {
       Write-View ([ordered]@{status='elements';mode=$env:NTW_MODE;iteration=$i;start=$j;elements=@($texts|Select-Object -Skip $j -First 12)})
    }
   }
 }
 Write-View @{mode=$env:NTW_MODE;status='observed'}
}finally{
 if(!$proc.HasExited){
  $null=$proc.CloseMainWindow()
  if(!$proc.WaitForExit(5000)){ $proc.Kill();$null=$proc.WaitForExit(3000) }
 }
 $proc.Dispose()
}
