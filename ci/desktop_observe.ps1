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
Add-Type -ReferencedAssemblies 'System.dll','System.Core.dll','System.Drawing.dll','System.Windows.Forms.dll' -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class TestWindow {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int cmd);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("winmm.dll")] public static extern uint waveOutGetNumDevs();
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h,System.Text.StringBuilder text,int n);
  [StructLayout(LayoutKind.Sequential)] struct Rect { public int x,y,r,b; }
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref System.Drawing.Point p);
  public static string Title(IntPtr h){
    var b=new System.Text.StringBuilder(512); GetWindowText(h,b,512);return b.ToString();
  }
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h,System.Text.StringBuilder text,int n);
  delegate bool Visit(IntPtr h,IntPtr p);
  [DllImport("user32.dll")] static extern bool EnumWindows(Visit visit,IntPtr p);
  public static string ClassName(IntPtr h){
    var b=new System.Text.StringBuilder(256); GetClassName(h,b,256);return b.ToString();
  }
  public static IntPtr[] Own(int pid){
    var list=new System.Collections.Generic.List<IntPtr>();
    EnumWindows(delegate(IntPtr h,IntPtr parameter){
      uint x; GetWindowThreadProcessId(h,out x);if(x==pid)list.Add(h);return true;
    },IntPtr.Zero);
    return list.ToArray();
  }
  public static bool Visible(IntPtr h){return IsWindowVisible(h);}
  public static IntPtr FindApp(int pid){
    IntPtr candidate=IntPtr.Zero;
    int count=0;
    foreach(var h in Own(pid)){
      if(!Visible(h)) continue;
      if(Title(h).StartsWith("Network Twin",StringComparison.OrdinalIgnoreCase))return h;
      if(ClassName(h)=="Window Class"){candidate=h;count++;}
    }
    return count==1?candidate:IntPtr.Zero;
  }
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr h,Visit visit,IntPtr p);
  [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
  public static IntPtr[] DialogParts(IntPtr parent,int pid){
    var result=new System.Collections.Generic.List<IntPtr>();
    uint owner;
    GetWindowThreadProcessId(parent,out owner);
    if(owner!=pid || ClassName(parent)!="#32770" || parent!=GetForegroundWindow() || !IsWindowVisible(parent))
        return result.ToArray();
    EnumChildWindows(parent,delegate(IntPtr child,IntPtr unused){
        uint actual; GetWindowThreadProcessId(child,out actual);
        if(actual==pid && IsWindowVisible(child)){
            var name=ClassName(child);
            int id=GetDlgCtrlID(child);
            if((name=="Button"&&id==1) || (name=="Edit"&&(id==1001||id==1148||id==1152)))result.Add(child);
        }
        return true;
    },IntPtr.Zero);
    return result.ToArray();
  }
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h,out Rect r);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode)]
  static extern IntPtr ReadCaption(IntPtr h,uint m,IntPtr capacity,System.Text.StringBuilder output,uint flags,uint ms,out IntPtr result);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW",CharSet=CharSet.Unicode)]
  static extern IntPtr SetCaption(IntPtr h,uint m,IntPtr zero,string value,uint flags,uint ms,out IntPtr result);
  [DllImport("user32.dll",EntryPoint="SendMessageTimeoutW")]
  static extern IntPtr ControlClick(IntPtr h,uint m,IntPtr w,IntPtr l,uint flags,uint ms,out IntPtr result);

  static bool OnScreen(IntPtr h) {
      Rect r;
      return IsWindowVisible(h) && IsWindowEnabled(h) && GetWindowRect(h,out r) && r.r>r.x && r.b>r.y &&
        System.Windows.Forms.SystemInformation.VirtualScreen.Contains(System.Drawing.Rectangle.FromLTRB(r.x,r.y,r.r,r.b));
  }
  static bool Match(IntPtr h,string expected){
      var buffer=new System.Text.StringBuilder(512);
      IntPtr length;
      if(ReadCaption(h,0x0D,(IntPtr)buffer.Capacity,buffer,3,2500,out length)==IntPtr.Zero ||
         length.ToInt64()!=buffer.Length)return false;
      var value=buffer.ToString();
      if(ClassName(h)=="Button")return String.Equals(value.Replace("&","").Trim(),expected,StringComparison.OrdinalIgnoreCase);
      return String.Equals(value,expected,StringComparison.Ordinal);
  }
  // A fallback only for two visible owned controls when the managed provider
  // exposes neither standard control. No path or data comes from the user.
  public static string SubmitFixture(IntPtr parent,int pid,string stage,string kind,string leaf){
      if(!System.Text.RegularExpressions.Regex.IsMatch(stage,"^S[1-4]$"))return "invalid-stage";
      string[] allowed={"save/review.sqlite3","open/review.sqlite3","save/limited","folder/invalid",
            "folder/inputs","folder/different","open/scope.sqlite3","save/study-review","folder/study-review"};
      if(Array.IndexOf(allowed,kind+"/"+leaf)<0)return "invalid-operation";
      var folder=@"C:\ntw-"+stage+@"-verified\e\software";
      var file=System.IO.Path.Combine(folder,leaf);
      if(!String.Equals(System.IO.Path.GetFullPath(file),file,StringComparison.Ordinal) ||
          !String.Equals(Environment.CurrentDirectory,folder,StringComparison.OrdinalIgnoreCase))return "unexpected-root";
      if(kind=="save"&&(System.IO.File.Exists(file)||System.IO.Directory.Exists(file)))return "already-exists";
      if(kind=="open"&&!System.IO.File.Exists(file))return "missing-file";
      if(kind=="folder"&&!System.IO.Directory.Exists(file))return "missing-folder";
      string name=kind=="open"?"Open":kind=="save"?"Save":"Select Folder";
      var controls=DialogParts(parent,pid);
      if(controls.Length!=2)return "incorrect-count";
      var action=Array.Find(controls,h=>ClassName(h)=="Button" && GetDlgCtrlID(h)==1);
      var field=Array.Find(controls,h=>ClassName(h)=="Edit");
      if(action==IntPtr.Zero || field==IntPtr.Zero)return "wrong-control-type";
      if(!OnScreen(action)||!OnScreen(field))return "control-not-visible";
      if(!Match(action,name))return "action-mismatch";
      IntPtr result;
      if(GetForegroundWindow()!=parent)return "lost-dialog";
      if(kind=="save" && leaf=="review.sqlite3"){
          // Replace the selected default name through the edit control. Wait
          // for the save picker to reconcile its filename and file type.
          if(ControlClick(field,0x00B1,IntPtr.Zero,(IntPtr)(-1),3,2500,out result)==IntPtr.Zero ||
             SetCaption(field,0x00C2,(IntPtr)1,file,3,2500,out result)==IntPtr.Zero)return "edit-refused";
          System.Threading.Thread.Sleep(580);
      }else if(SetCaption(field,0x0C,IntPtr.Zero,file,3,2500,out result)==IntPtr.Zero||
          result==IntPtr.Zero)return "edit-refused";
      var check=DialogParts(parent,pid);
      if(check.Length!=2||Array.IndexOf(check,action)<0||Array.IndexOf(check,field)<0||
         !OnScreen(field)||!OnScreen(action)||!Match(field,file)||!Match(action,name))return "confirmation-failed";
      if(GetForegroundWindow()!=parent || ControlClick(action,0x00F5,IntPtr.Zero,IntPtr.Zero,3,5000,out result)==IntPtr.Zero)
          return "unconfirmed-click";
      return "confirmed";
  }
  [StructLayout(LayoutKind.Explicit,Size=40)] struct Input {
    [FieldOffset(0)] public uint type;
    [FieldOffset(8)] public ushort key;
    [FieldOffset(10)] public ushort scan;
    [FieldOffset(12)] public uint flags;
  }
  [DllImport("user32.dll",SetLastError=true)] static extern uint SendInput(uint n,Input[] events,int size);
  public static bool Press(IntPtr h, int pid, int key,int mod){
    if(FindApp(pid)!=h || GetForegroundWindow()!=h || IntPtr.Size!=8)return false;
    var seq=new System.Collections.Generic.List<Input>();
    if(mod!=0)seq.Add(new Input{type=1,key=(ushort)mod});
    seq.Add(new Input{type=1,key=(ushort)key});
    seq.Add(new Input{type=1,key=(ushort)key,flags=2});
    if(mod!=0)seq.Add(new Input{type=1,key=(ushort)mod,flags=2});
    return SendInput((uint)seq.Count,seq.ToArray(),40)==seq.Count;
  }
  public const string Fixture="Orders \u0641\u0631\u064a\u0642 \u0627\u0644\u062a\u0634\u063a\u064a\u0644 2001:0db8:1234:5678:0001:0002:0003:0004";
  public static bool ReviewText(IntPtr h,int pid) {
    if(FindApp(pid)!=h || GetForegroundWindow()!=h || IntPtr.Size!=8 || Title(h)!="Network Twin")return false;
    var seq=new System.Collections.Generic.List<Input>();
    foreach(char c in Fixture) {
      seq.Add(new Input{type=1,scan=c,flags=4});
      seq.Add(new Input{type=1,scan=c,flags=6});
    }
    return SendInput((uint)seq.Count,seq.ToArray(),40)==seq.Count;
  }
  public static int[] EdgeColors(IntPtr h,int x,int y,int w,int height) {
    int[] result=new int[3];
    if(GetForegroundWindow()!=h || w<8 || height<8 || w>3000 || height>2000)return result;
    var box=new System.Drawing.Rectangle(x,y,w,height);
    if(!System.Windows.Forms.SystemInformation.VirtualScreen.Contains(box))return result;
    using(var bmp=new System.Drawing.Bitmap(w,height)){
      using(var g=System.Drawing.Graphics.FromImage(bmp))g.CopyFromScreen(box.Location,System.Drawing.Point.Empty,box.Size);
      for(int j=0;j<height;j++)for(int i=0;i<w;i++){
        if(i>4 && j>4 && i<w-5 && j<height-5)continue;
        var c=bmp.GetPixel(i,j);
        if(c.R<35&&c.G<35&&c.B<35)result[0]++;
        if(c.R>235&&c.G>235&&c.B>235)result[1]++;
      }
    }
    result[2]=2*(w+height);return result;
  }
  public static string Frame(IntPtr h) {
    Rect rc;
    var tl=new System.Drawing.Point(0,0);
    if(GetForegroundWindow()!=h || !GetClientRect(h,out rc) || !ClientToScreen(h,ref tl))return "unavailable";
    var box=System.Drawing.Rectangle.Intersect(new System.Drawing.Rectangle(tl.X,tl.Y,rc.r,rc.b),System.Windows.Forms.SystemInformation.VirtualScreen);
    if(box.Width<16 || box.Height<16)return "empty";
    using(var image=new System.Drawing.Bitmap(box.Width,box.Height)) {
      using(var canvas=System.Drawing.Graphics.FromImage(image)) canvas.CopyFromScreen(box.Location,System.Drawing.Point.Empty,box.Size);
      using(var hsh=System.Security.Cryptography.SHA256.Create()){
        var colors=new System.Collections.Generic.HashSet<int>();
        var samples=new System.Collections.Generic.List<byte>();
        for(int y=0;y<box.Height;y+=5)for(int x=0;x<box.Width;x+=5){
          var c=image.GetPixel(x,y);colors.Add(c.ToArgb());samples.Add(c.R);samples.Add(c.G);samples.Add(c.B);
        }
        return string.Format("{0}x{1}/{2}x{3}/{4}/{5}",rc.r,rc.b,box.Width,box.Height,colors.Count,
             BitConverter.ToString(hsh.ComputeHash(samples.ToArray())).Replace("-","").ToLowerInvariant());
      }
    }
  }
}
'@
$nativeProvider='framework-default'
if($env:NTW_SUITE -and $env:NTW_SUITE -notin @('keyboard','study')){
    try{
       $provider=[Reflection.AssemblyName]::new('UIAutomationClientsideProviders, Version=4.0.0.0, Culture=neutral, PublicKeyToken=31bf3856ad364e35')
       [System.Windows.Automation.ClientSettings]::RegisterClientSideProviderAssembly($provider)
       $nativeProvider='client-provider-registered'
    }catch{
       $nativeProvider='client-provider-unavailable'
    }
}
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
   $window=[TestWindow]::FindApp($proc.Id)
 } while ($window -eq [IntPtr]::Zero -and [datetime]::UtcNow -lt $until)
 if ($proc.HasExited) {
    Write-View ([ordered]@{mode=$env:NTW_MODE; status='exited'; code=$proc.ExitCode; error=($errors.Result -split '\r?\n'|Select-Object -First 4) -join ' '})
    return
 }
 $all=@([TestWindow]::Own($proc.Id)|ForEach-Object { [ordered]@{name=[TestWindow]::Title($_);class=[TestWindow]::ClassName($_);visible=[TestWindow]::Visible($_)} })
 Write-View ([ordered]@{mode=$env:NTW_MODE;status='windows';owned=$all})
 if($window -eq [IntPtr]::Zero){Write-View @{mode=$env:NTW_MODE;status='no-window'};return}
 $null=[TestWindow]::ShowWindowAsync($window,3)
 Start-Sleep -Milliseconds 500
 $null=[TestWindow]::SetForegroundWindow($window)
 $node=[System.Windows.Automation.AutomationElement]::FromHandle($window)
 if($node.Current.ProcessId -ne $proc.Id){ throw 'Different app' }
 $activation=$node
 Start-Sleep -Milliseconds 600
 $a=[Windows.Forms.SystemInformation]::VirtualScreen
 $screen=[ordered]@{mode=$env:NTW_MODE; status='window'; screen=@($a.Width,$a.Height)
     name=$node.Current.Name; winTitle=[TestWindow]::Title($window); audioDevices=[TestWindow]::waveOutGetNumDevs(); dpi=[TestWindow]::GetDpiForWindow($window)
     active=([TestWindow]::GetForegroundWindow() -eq $window); session=$proc.SessionId
     renderer=@($proc.Modules|Where-Object { $_.ModuleName -in @('opengl32.dll','libgallium_wgl.dll') }|ForEach-Object {[ordered]@{name=$_.ModuleName;location=($_.FileName.StartsWith("$base\"));sha=(Get-ModuleSha $_.FileName)}})}
 Write-View $screen
 if($env:NTW_SUITE -ceq 'study'){
   if($env:NTW_MODE -cne 'software' -or !$screen.active -or $screen.winTitle -cne 'Network Twin' -or $screen.renderer.Count -ne 2){throw 'A foreground window is required'}
   . (Join-Path $PSScriptRoot 'study_views.ps1')
   return
 }
 if($env:NTW_SUITE -in @('save','reopen','handoff','import','out-of-scope','wrong-output','stage-save','stage-open')){
   if ($env:NTW_MODE -cne 'software' -or !$screen.active -or $screen.winTitle -cne 'Network Twin' -or $screen.renderer.Count -ne 2){
     throw 'File checks require a foreground application on the isolated test VM'
   }
   . (Join-Path $PSScriptRoot 'file_interactions.ps1')
   Invoke-SyntheticFileExercise
   return
 }
 $keys=@('','{TAB}','{TAB}','^2','^3','^4','^1')
 if($stage -ne 'S1'){$keys=@('','{TAB}','{TAB}','{TAB}','{TAB}','+{TAB}')}
 $checking=$env:NTW_SUITE -eq 'keyboard'
 if ($checking) {
   $keys=@('','{TAB}','{TAB}','+{TAB}','{F6}','{ESC}')
   if($stage -eq 'S1') { $keys+=@('{F6}','findled','{ENTER}','activate0') }
   if($stage -eq 'S4') {
      $keys+=@('^I','^3','^P','^1','^F','{ESC}','{F6}','find3','{ENTER}','activate3')
   }
   if($stage -in 'S3','S4') { $keys+=@('{F6}','find1','{ENTER}','activate1') }
   if($stage -eq 'S2') { $keys+=@('{F6}','find2','{ENTER}','activate2','{F6}','find1','{ENTER}','activate1') }
   $keys+=@('^1','^2','^F','filter','{F3}','nomatch','clear','+{F3}','^3','^4','^1','^0','zoom150','^2','^F','^1','zoom200','^2','^F','^0','^1')
   $keys+=@('^K','findmap','{ENTER}','activateMap','{F3}','{F3}','+{F3}','{F6}','findmember','{ENTER}','activateMember','^2','^1')
 }
 $focus=@()
 for ($i=0;$i -lt $keys.Count;$i++) {
   Start-Sleep -Milliseconds $(if($checking -and $i -gt 0){150}else{1550})
   $proc.Refresh()
   if ($proc.HasExited) { Write-View @{mode=$env:NTW_MODE; status='exit-after-window';code=$proc.ExitCode}; return }
   $pressed=$false
   if ($i -gt 0 -and [TestWindow]::GetForegroundWindow() -eq $window){
      $key=9;$mod=0
      $keyName=$keys[$i]
      if($keyName.StartsWith('^')){$key=[int][char]$keyName[1];$mod=17}
      if($keyName.StartsWith('+')){$mod=16}
      $steps=@()
      switch ($keyName) {
         '{F6}' {$key=117}
         '{ESC}' {$key=27}
         '{F3}' {$key=114}
         '+{F3}' {$key=114}
         '{ENTER}' { $key=if($focus.Count -eq 1 -and $focus[0].name -eq 'Find a control'){13}else{0} }
         'activate0' {$key=if($focus.Count -eq 1 -and $focus[0].name -eq 'Source ledger'){13}else{0}}
         'activate1' {$key=if($focus.Count -eq 1 -and $focus[0].name -eq 'S1 Evidence'){13}else{0}}
         'activate2' {$key=if($focus.Count -eq 1 -and $focus[0].name -eq 'Request timeline'){13}else{0}}
         'activate3' {$key=if($focus.Count -eq 1 -and $focus[0].name -eq 'S3 Compare'){13}else{0}}
         'findmap' {$steps=@(77,65,80,32,84,65,66)}
         'findmember' {$steps=@(77,69,77,66,69,82,32,66,32,191)}
         'activateMap' {$key=if($focus.Count -eq 1 -and $focus[0].name -eq 'Map table'){13}else{0}}
         'activateMember' {$key=if($focus.Count -eq 1 -and $focus[0].name -eq 'Member B / B1 / WB'){13}else{0}}
         'findled' {$steps=@(76,69,68,71)}
         'find1' {$steps=@(83,49)}
         'find2' {$steps=@(84,73,77,69,76)}
         'find3' {$steps=@(83,51)}
         'filter' {$steps=@(66,49)}
         'nomatch' {$key=90}
         'clear' {$steps=@(65,8)}
         'zoom150' {$steps=@(187,187,187,187,187)}
         'zoom200' {$steps=@(187,187,187,187,187)}
      }
      if ($steps.Count -gt 0){
        $pressed=$true
        foreach ($code in $steps) {
            $chord=if($code -eq 187 -or ($keyName -eq 'clear' -and $code -eq 65)){17}else{0}
            if(![TestWindow]::Press($window,$proc.Id,$code,$chord)) {$pressed=$false;break}
            Start-Sleep -Milliseconds 170
        }
      } elseif ($key -gt 0) {
        $pressed=[TestWindow]::Press($window,$proc.Id,$key,$mod)
      }
      Start-Sleep -Milliseconds $(if($keyName -like 'activate*' -or $keyName -match '^\^[13IP]$'){1000}else{620})
   }
   $node=[Windows.Automation.AutomationElement]::FromHandle($window)
   if($node.Current.ProcessId -ne $proc.Id){throw 'Unexpected UIA owner'}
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
   $cached=-1
   try { $cached=$activation.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition).Count }catch{}
   $realName=""
   try{
     $f=[Windows.Automation.AutomationElement]::FocusedElement
     if($null -ne $f -and $f.Current.ProcessId -eq $proc.Id){$realName=[string]$f.Current.Name}
   }catch{}
   $ink=@(0,0,0)
   if($focus.Count -eq 1 -and $focus[0].rect.Count -eq 4){
     $xy=$focus[0].rect
     $ink=@([TestWindow]::EdgeColors($window,$xy[0],$xy[1],$xy[2],$xy[3]))
   }
   Write-View ([ordered]@{status='tree';edge=$ink;cached=$cached;pressed=$pressed;class=[TestWindow]::ClassName($window);root=$node.Current.Name;frame=[TestWindow]::Frame($window);keyboard=$realName;mode=$env:NTW_MODE;iteration=$i;sent=$keys[$i];foreground=([TestWindow]::GetForegroundWindow() -eq $window);count=$texts.Count;focus=$focus;focusable=@($texts|Where-Object {$_.tab}).Count})
   if($checking -or $i -eq 0 -or $i -ge 3) {
    for($j=0;$j -lt $texts.Count;$j+=12) {
       Write-View ([ordered]@{status='elements';mode=$env:NTW_MODE;iteration=$i;start=$j;elements=@($texts[$j..([Math]::Min($j+11,$texts.Count-1))])})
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
