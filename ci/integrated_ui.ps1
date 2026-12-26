# An S5-only observer. Run on the interactive desktop of the disposable Windows job.
# These adapters use the same process ownership checks as desktop_observe.ps1.
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$stage=$env:NTW_STAGE
$root='C:\ntw-S5-verified'
$base=$env:NTW_APP_ROOT
$spot=$env:NTW_QA_ROOT
$suite=$env:NTW_SUITE
$ordinary=$env:NTW_MODE -ceq 'native'
$expectedMode=if($suite -ceq 'stock'){'stock'}elseif($suite -ceq 'plain-copy'){'plain-copy'}elseif($ordinary){'native'}else{'software'}
$expectedWork=if($suite -ceq 'stock'){"$root\e\stock"}elseif($ordinary){"$root\e\native"}else{"$root\e\software"}
if ($env:RUNNER_ENVIRONMENT -cne 'github-hosted' -or $env:GITHUB_REPOSITORY_ID -cne '1509603043' -or
    $env:RUNNER_OS -cne 'Windows' -or $env:GITHUB_JOB -cne 'windows' -or
    $stage -cne 'S5' -or $env:NTW_UI_JOB -cnotmatch '^[1-9][0-9]*$' -or
    $suite -cnotin @('stock','plain-copy','routes','explain','compare','scale','save','open','room','timing','warehouse','population','policy') -or
    ($suite -cin @('timing','warehouse','population','policy') -and !$ordinary) -or
    $env:NTW_MODE -cne $expectedMode -or $spot -cne $expectedWork -or
    [Environment]::CurrentDirectory -ine $spot -or
    $base -cnotmatch '^C:\\ntw-S5-verified\\(t\\pairs|software)\\[0-9a-f]{64}$' -or
    ![Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    throw 'A dedicated hosted interactive job is required'
}
if ((($suite -ceq 'stock') -or $ordinary) -ne $base.StartsWith("$root\t\pairs\")) {throw 'Incorrect runtime directory'}
function Get-ModuleSha([string]$FilePath) {
 $algo=[Security.Cryptography.SHA256]::Create()
 $inputFile=[System.IO.File]::OpenRead($FilePath)
 try { return [BitConverter]::ToString($algo.ComputeHash($inputFile)).Replace('-','').ToLowerInvariant() }
 finally { $inputFile.Dispose(); $algo.Dispose() }
}
function Write-View($record) { [Console]::WriteLine('VIEW '+($record|ConvertTo-Json -Depth 6 -Compress)) }
function Get-StartupEvidence([string]$Message) {
    # Keep diagnostics bounded. Do not print arbitrary stderr or profile locations.
    $kind='unclassified'
    if(!$Message){$kind='empty'}
    elseif($Message.Contains('egui_glow requires opengl 2.0+')){$kind='egui_glow requires opengl 2.0+'}
    elseif($Message.Contains('PainterError')){$kind='PainterError'}
    elseif($Message -match 'glutin'){$kind='glutin'}
    elseif($Message -match 'OpenGL'){$kind='OpenGL'}
    $hash=[Security.Cryptography.SHA256]::Create()
    try{
        $bytes=[Text.Encoding]::UTF8.GetBytes($Message)
        $identity=[BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-','').ToLowerInvariant()
        return [ordered]@{diagnostic=$kind;stderr_text_sha256=$identity;utf8_bytes=$bytes.Length}
    }finally{$hash.Dispose()}
}
Add-Type -AssemblyName UIAutomationTypes,UIAutomationClient,WindowsBase,System.Windows.Forms,System.Drawing
Add-Type -ReferencedAssemblies 'System.dll','System.Core.dll','System.Drawing.dll','System.Windows.Forms.dll' -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class TestWindow {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int cmd);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr h,int x,int y,int width,int height,bool repaint);
  [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h,ref System.Drawing.Point p);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(System.Drawing.Point at);
  [DllImport("user32.dll")] static extern bool GetCursorPos(out System.Drawing.Point at);
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x,int y);
  [StructLayout(LayoutKind.Sequential)] struct Placement {
    public uint length,flags,showCmd;
    public int minX,minY,maxX,maxY;
    public Rect normal;
  }
  [DllImport("user32.dll")] static extern bool GetWindowPlacement(IntPtr h,ref Placement place);
  public static int[] Geometry(IntPtr h,int pid){
    uint owner;
    GetWindowThreadProcessId(h,out owner);
    var place=new Placement{length=(uint)Marshal.SizeOf(typeof(Placement))};
    Rect client;
    if(owner!=pid || !GetWindowPlacement(h,ref place) || !GetClientRect(h,out client))return new int[]{-1,0,0};
    return new int[]{(int)place.showCmd,client.r,client.b};
  }
  public static bool SizeTestWindow(IntPtr h,int pid){
    if(FindApp(pid)!=h || GetForegroundWindow()!=h || Title(h)!="Network Twin" ||
       IsIconic(h) || IsZoomed(h) || Geometry(h,pid)[0]!=1)return false;
    Rect old;
    if(!GetWindowRect(h,out old))return false;
    bool same=old.r-old.x==990 && old.b-old.y==689;
    return MoveWindow(h,12,10,same?1000:990,same?699:689,true);
  }
  // A posted mouse message does not establish the pointer location used by
  // the application. Operate only on the live, owned, maximized test surface.
  static bool Target(IntPtr h,int pid,int x,int y){
    if(IntPtr.Size!=8 || FindApp(pid)!=h || GetForegroundWindow()!=h || Title(h)!="Network Twin" ||
       IsIconic(h) || !IsZoomed(h) || System.Windows.Forms.SystemInformation.MouseButtonsSwapped ||
       System.Windows.Forms.Control.MouseButtons!=System.Windows.Forms.MouseButtons.None)return false;
    var p=new System.Drawing.Point(x,y);
    Rect bounds;
    return System.Windows.Forms.SystemInformation.VirtualScreen.Contains(p) && WindowFromPoint(p)==h &&
           ScreenToClient(h,ref p) && GetClientRect(h,out bounds) && p.X>=0 && p.Y>=0 && p.X<bounds.r && p.Y<bounds.b;
  }
  static System.Drawing.Point original,placed;
  static bool moved;
  public static bool MoveToStudy(IntPtr h,int pid,int x,int y){
    if(moved || !Target(h,pid,x,y) || !GetCursorPos(out original))return false;
    placed=new System.Drawing.Point(x,y);
    moved=SetCursorPos(x,y);
    return moved;
  }
  public static bool RestorePointer(IntPtr h,int pid){
    if(!moved)return true;
    if(!CursorOnStudy(h,pid,placed.X,placed.Y) || !SetCursorPos(original.X,original.Y))return false;
    moved=false;
    System.Drawing.Point now;
    return GetCursorPos(out now) && now==original;
  }
  public static bool CursorOnStudy(IntPtr h,int pid,int x,int y){
    System.Drawing.Point actual;
    return Target(h,pid,x,y) && GetCursorPos(out actual) && actual.X==x && actual.Y==y;
  }
  public static uint ClickStudy(IntPtr h,int pid,int x,int y){
    if(!CursorOnStudy(h,pid,x,y))return 0;
    Input[] pair={new Input{type=0,mouseFlags=2},new Input{type=0,mouseFlags=4}};
    uint sent=SendInput(2,pair,40);
    // A partial action fails the gate. Release a lone press before leaving
    // this disposable test surface, without ever repeating the activation.
    if(sent==1 && GetForegroundWindow()==h && FindApp(pid)==h)
        SendInput(1,new Input[]{pair[1]},40);
    return sent;
  }
  public static int[] StudyFill(IntPtr h,int pid,int x,int y){
    if(!Target(h,pid,x,y))return new int[0];
    using(var image=new System.Drawing.Bitmap(5,5)){
      using(var g=System.Drawing.Graphics.FromImage(image))g.CopyFromScreen(x-2,y-2,0,0,image.Size);
      int red=0,green=0,blue=0;
      for(int i=0;i<5;++i)for(int j=0;j<5;++j){
        var c=image.GetPixel(i,j);red+=c.R;green+=c.G;blue+=c.B;
      }
      return new int[]{red/25,green/25,blue/25};
    }
  }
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
      if(stage!="S5")return "invalid-stage";
      string[] allowed={"save/input.json","save/report.json","open/input.json","open/report.json",
                        "folder/warehouse","folder/population","folder/policy"};
      if(Array.IndexOf(allowed,kind+"/"+leaf)<0)return "invalid-operation";
      var folder=Environment.CurrentDirectory;
      bool native=String.Equals(folder,@"C:\ntw-S5-verified\e\native",StringComparison.OrdinalIgnoreCase);
      if(!native && (kind=="folder" || !String.Equals(folder,@"C:\ntw-S5-verified\e\software",StringComparison.OrdinalIgnoreCase)))
          return "unexpected-root";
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
      if(kind=="save"){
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
    [FieldOffset(20)] public uint mouseFlags;
  }
  [DllImport("user32.dll",SetLastError=true)] static extern uint SendInput(uint n,Input[] events,int size);
  public static bool Press(IntPtr h, int pid, int key,int mod){
    if(FindApp(pid)!=h || GetForegroundWindow()!=h || IntPtr.Size!=8 || mod!=0 || (key!=13 && key!=117 && key!=27))return false;
    var seq=new System.Collections.Generic.List<Input>();
    if(mod!=0)seq.Add(new Input{type=1,key=(ushort)mod});
    seq.Add(new Input{type=1,key=(ushort)key});
    seq.Add(new Input{type=1,key=(ushort)key,flags=2});
    if(mod!=0)seq.Add(new Input{type=1,key=(ushort)mod,flags=2});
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
if($suite -in @('save','open','warehouse','population','policy')){
    try{
       $provider=[Reflection.AssemblyName]::new('UIAutomationClientsideProviders, Version=4.0.0.0, Culture=neutral, PublicKeyToken=31bf3856ad364e35')
       [System.Windows.Automation.ClientSettings]::RegisterClientSideProviderAssembly($provider)
       $nativeProvider='client-provider-registered'
    }catch{
       $nativeProvider='client-provider-unavailable'
    }
}
$script:filePhase='startup'
$script:descendants=[Windows.Automation.TreeScope]::Descendants
$script:trueItems=[Windows.Automation.Condition]::TrueCondition
function Write-FileCheck([string]$Name,[bool]$OK){
    $script:filePhase=$Name
    Write-View ([ordered]@{status='file-check';suite=$env:NTW_SUITE;name=$Name;ok=$OK})
    if(!$OK){throw "Failed $Name"}
}
function Invoke-OwnedDialog([string]$Kind,[string]$Leaf) {
    $script:filePhase="dialog $Kind $Leaf"
    if(("$Kind/$Leaf") -cnotin @('save/input.json','save/report.json','open/input.json','open/report.json',
                                'folder/warehouse','folder/population','folder/policy')){
       throw 'Unapproved path'
    }
    $file=[IO.Path]::Combine($spot,$Leaf)
    if([IO.Path]::GetFullPath($file) -cne $file){throw 'Invalid destination'}
    if($Kind -eq 'save' -and ([IO.File]::Exists($file) -or [IO.Directory]::Exists($file))){throw 'Output already exists'}
    if($Kind -eq 'open' -and ![IO.File]::Exists($file)){throw 'Missing catalog'}
    if($Kind -eq 'folder' -and (!$ordinary -or $Leaf -cne $suite -or ![IO.Directory]::Exists($file))){
        throw 'Missing saved exercise'
    }
    $end=[datetime]::UtcNow.AddSeconds(12)
    $handle=[IntPtr]::Zero
    do {
       $front=[TestWindow]::GetForegroundWindow()
       if ($front -ne $window -and $front -in [TestWindow]::Own($proc.Id) -and
           [TestWindow]::Visible($front) -and [TestWindow]::ClassName($front) -ceq '#32770'){
          $handle=$front
          break
       }
       Start-Sleep -Milliseconds 180
    }while([datetime]::UtcNow -lt $end)
    if($handle -eq [IntPtr]::Zero){throw 'No owned file dialog'}
    $null=[TestWindow]::ShowWindowAsync($handle,3)
    Start-Sleep -Milliseconds 950
    $dialog=[Windows.Automation.AutomationElement]::FromHandle($handle)
    if($dialog.Current.ProcessId -ne $proc.Id -or [TestWindow]::GetForegroundWindow() -ne $handle){throw 'Unexpected dialog owner'}
    $expected=@{save='Save';open='Open';folder='Select Folder'}[$Kind]
    $ids=@()
    $buttonHints=@()
    $editHints=@()
    $edits=@()
    $actions=@()
    $widgets=@($dialog.FindAll($script:descendants,$script:trueItems))
    $native=@([TestWindow]::DialogParts($handle,$proc.Id))
    foreach ($owned in $native) {
        $found=[Windows.Automation.AutomationElement]::FromHandle($owned)
        if ($found.Current.ProcessId -eq $proc.Id){$widgets+=$found}
    }
    $seen=@{}
    foreach ($x in $widgets){
      try{
        $item=$x.Current
        $cls=$item.ControlType.ProgrammaticName.Split('.')[-1]
        if ($cls -notin @('Edit','Button','ComboBox')){continue}
        $runtime=($x.GetRuntimeId() -join '.')
        if (!$runtime -or $seen.ContainsKey($runtime)){continue}
        $seen[$runtime]=$true
        $id=[string]$item.AutomationId
        $same=($item.ProcessId -eq $proc.Id)
        $label=([string]$item.Name).Trim()
        $editName=($label -match '^(File name|Folder)(:|$)')
        $actionName=($label -eq $expected)
        $ok=($same -and $item.IsEnabled -and !$item.IsOffscreen)
        if ($id -cmatch '^[A-Za-z0-9]{1,32}$'){$ids+="$cls/$id"}
        if($cls -eq 'Edit' -or ($cls -eq 'Button' -and ($actionName -or $id -ceq '1'))){
            $desc=[ordered]@{role=$cls;id=($id -replace '[^0-9A-Za-z_-]','');owned=$same;enabled=$item.IsEnabled;off=$item.IsOffscreen;edit=$editName;confirm=$actionName;focus=$item.HasKeyboardFocus}
            if($cls -eq 'Edit'){$editHints+=$desc}else{$buttonHints+=$desc}
        }
        if(!$ok){continue}
        if($cls -eq 'Edit' -and $id -in @('1001','1148','1152') -and $editName){
           $edits+=$x
        }
        if($cls -eq 'Button' -and $id -ceq '1' -and $actionName){
           $actions+=$x
        }
      }catch [Windows.Automation.ElementNotAvailableException]{}
    }
    $api='uia'
    $apiResult='present'
    if($edits.Count -eq 0 -and $actions.Count -eq 0 -and $native.Count -eq 2){
       $api='win32'
       $apiResult=[TestWindow]::SubmitFixture($handle,$proc.Id,$stage,$Kind,$Leaf)
    }
    Write-View ([ordered]@{status='native-dialog';dialog_type=$Kind;target=$Leaf;api=$api;provider=$nativeProvider;confirmation=$apiResult;fields=$edits.Count;buttons=$actions.Count;children=$widgets.Count;direct=$native.Count;ids=@($ids|Select-Object -First 35);editHints=$editHints;buttonHints=$buttonHints})
    if($api -eq 'uia'){
    if($edits.Count -ne 1 -or $actions.Count -ne 1){throw 'Ambiguous dialog'}
    if($actions[0].Current.Name -ne $expected){throw 'Unrecognized action'}
    $field=$edits[0].GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
    if($field.Current.IsReadOnly -or [TestWindow]::GetForegroundWindow() -ne $handle){throw 'Input unavailable'}
    $field.SetValue($file)
    Start-Sleep -Milliseconds 260
    if($field.Current.Value -cne $file -or [TestWindow]::GetForegroundWindow() -ne $handle){throw 'Path not confirmed'}
    $confirmation=$actions[0].GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern)
    $confirmation.Invoke()
    }elseif($apiResult -cne 'confirmed'){throw 'No verified platform control pair'}
    Start-Sleep -Milliseconds 650
    $end=[datetime]::UtcNow.AddSeconds(9)
    while([TestWindow]::GetForegroundWindow() -ne $window -and [datetime]::UtcNow -lt $end){Start-Sleep -Milliseconds 200}
    Write-FileCheck "accepted $Kind $Leaf" ([TestWindow]::GetForegroundWindow() -eq $window -and ![TestWindow]::Visible($handle))
}
function Get-StudyItems {
    if([TestWindow]::FindApp($proc.Id) -ne $window -or [TestWindow]::GetForegroundWindow() -ne $window){throw 'Lost app'}
    $tree=[Windows.Automation.AutomationElement]::FromHandle($window)
    if($tree.Current.ProcessId -ne $proc.Id -or $tree.Current.Name -cne 'Network Twin'){throw 'Wrong process'}
    return $tree.FindAll([Windows.Automation.TreeScope]::Descendants,[Windows.Automation.Condition]::TrueCondition)
}
function Get-StudyButton([string]$Name) {
    $until=[DateTime]::UtcNow.AddSeconds(8)
    do {
        $found=@()
        foreach($el in @(Get-StudyItems)){
           try{
               $v=$el.Current
               if($v.ProcessId -eq $proc.Id -and $v.IsEnabled -and
                  $v.ControlType.ProgrammaticName -ceq 'ControlType.Button' -and
                  (([string]$v.Name -replace '\s+',' ').Trim()) -ceq $Name){
                   $found+=$el
               }
           }catch [Windows.Automation.ElementNotAvailableException]{}
        }
        if($found.Count -eq 1){return $found[0]}
        if($found.Count -gt 1){throw 'Ambiguous button'}
        Start-Sleep -Milliseconds 350
    }while([DateTime]::UtcNow -lt $until)
    throw 'No enabled button'
}

function Invoke-StudyChoice([string]$Area,[string]$Name,[string[]]$Expected){
    $step='target'
    try{
        $item=Get-StudyButton $Name
        $step='focus'
        $item.SetFocus()
        $limit=[Datetime]::UtcNow.AddSeconds(3)
        do{
            Start-Sleep -Milliseconds 300
            $target=[Windows.Automation.AutomationElement]::FocusedElement
            if($null -ne $target -and $target.Current.ProcessId -eq $proc.Id -and
               $target.Current.HasKeyboardFocus -and $target.Current.IsEnabled -and
               $target.Current.ControlType.ProgrammaticName -ceq 'ControlType.Button' -and
               (([string]$target.Current.Name -replace '\s+',' ').Trim()) -ceq $Name){
                break
            }
            $target=$null
        }while([datetime]::UtcNow -lt $limit)
        if($null -eq $target){throw 'Focus unavailable'}
        Start-Sleep -Milliseconds 390
        $current=$target.Current
        $b=$current.BoundingRectangle
        $off=$current.IsOffscreen
        $ring=@([TestWindow]::EdgeColors($window,[int]$b.X,[int]$b.Y,[int]$b.Width,[int]$b.Height))
        $step='activate'
        if(!$current.HasKeyboardFocus -or !$current.IsEnabled -or ![TestWindow]::Press($window,$proc.Id,13,0)){
            throw 'Key not sent'
        }
        if($Area -eq 'file'){return}
        $step='applied'
        $until=[DateTime]::UtcNow.AddSeconds(8)
        do {
            Start-Sleep -Milliseconds 680
            $shown=@()
            $empty=@()
            $named=0
            foreach($el in @(Get-StudyItems)){
                try{
                    $v=$el.Current
                    if($v.ProcessId -ne $proc.Id){continue}
                    $text=([string]$v.Name -replace '\s+',' ').Trim()
                    $role=$v.ControlType.ProgrammaticName.Split('.')[-1]
                    if($role -eq 'Text' -and $text -cin $Expected){$shown+=$text}
                    if($v.IsEnabled -and $v.IsKeyboardFocusable){
                        if(!$text){
                           $box=$v.BoundingRectangle
                           $empty+=[ordered]@{role=$role;rect=@([int]$box.X,[int]$box.Y,[int]$box.Width,[int]$box.Height)}
                        }else{$named++}
                    }
                }catch [Windows.Automation.ElementNotAvailableException]{}
            }
            if($shown.Count -gt 0){break}
        }while([DateTime]::UtcNow -lt $until)
        $frame=[TestWindow]::Frame($window)
        Write-View ([ordered]@{status='study';area=$Area;requested=$Name;observed=$shown;edge=$ring;
          rect=@([int]$b.X,[int]$b.Y,[int]$b.Width,[int]$b.Height);off=$off;
          named=$named;missing=@($empty|Select-Object -First 12);frame=$frame;confirmed=($shown.Count -gt 0)})
    }catch{
        if($Area -eq 'file'){throw}
        Write-View ([ordered]@{status='study';area=$Area;requested=$Name;confirmed=$false;step=$step;exception=$_.Exception.GetType().Name;at=$_.InvocationInfo.ScriptLineNumber})
    }
}

function Wait-Label([string]$Label) {
    $until=[datetime]::UtcNow.AddSeconds(12)
    do {
        Start-Sleep -Milliseconds 350
        foreach($el in @(Get-StudyItems)){
            try{
                $v=$el.Current
                if($v.ProcessId -eq $proc.Id -and (([string]$v.Name -replace '\s+',' ').Trim()) -ceq $Label){
                    Write-View ([ordered]@{status='label';text=$Label;frame=[TestWindow]::Frame($window)})
                    return
                }
            }catch [Windows.Automation.ElementNotAvailableException]{}
        }
    }while([datetime]::UtcNow -lt $until)
    throw "Expected label missing: $Label"
}

function Test-StudyFile([string]$Command,[string]$Kind,[string]$Leaf,[string]$Status) {
    Invoke-StudyChoice 'file' ($Command+[char]0x2026) @()
    Invoke-OwnedDialog $Kind $Leaf
    Wait-Label $Status
}

function Test-Record {
    Invoke-StudyChoice 'record' 'Record' @('REVIEW DIGEST')
    Wait-Label 'INPUT DIGEST'
    $until=[datetime]::UtcNow.AddSeconds(9)
    do {
        $values=@()
        foreach($el in @(Get-StudyItems)){
            try{
                $v=$el.Current
                if($v.ProcessId -ne $proc.Id){continue}
                foreach($value in @($v.Name,$v.HelpText)){
                    $value=([string]$value -replace '\s+','')
                    if($value -cmatch '^[a-f0-9]{64}$'){$values+=$value}
                }
            }catch [Windows.Automation.ElementNotAvailableException]{}
        }
        if($values.Count -ge 2){break}
        Start-Sleep -Milliseconds 400
    }while([datetime]::UtcNow -lt $until)
    Write-View ([ordered]@{status='record';digests=@($values|Sort-Object -Unique)})
}
function Get-RouteState {
    $s4=$false
    $s5=$false
    foreach($el in @(Get-StudyItems)){
        try{
            $row=$el.Current
            if($row.ProcessId -ne $proc.Id){continue}
            $text=([string]$row.Name -replace '\s+',' ').Trim()
            if($text -ceq 'S4 / EXTEND'){$s4=$true}
            if($text -ceq 'S5 / SCALE'){$s5=$true}
        }catch [Windows.Automation.ElementNotAvailableException]{}
    }
    return [ordered]@{extend=$s4;scale=$s5}
}
function Get-ScaleTarget {
    $button=Get-StudyButton 'S5 Scale'
    $v=$button.Current
    $b=$v.BoundingRectangle
    if($v.ProcessId -ne $proc.Id -or !$v.IsEnabled -or $v.IsOffscreen -or $b.Width -lt 15 -or $b.Height -lt 10){
        throw 'Missing pointer target'
    }
    return @([int]$b.X,[int]$b.Y,[int]$b.Width,[int]$b.Height)
}
function Wait-SurfaceState([string]$Step,[int]$Command,[string]$InitialSize='') {
    if($proc.HasExited -or [TestWindow]::Geometry($window,$proc.Id)[0] -lt 0){throw 'Owned window required'}
    $posted=$true
    if($Command -ne 0){$posted=[TestWindow]::ShowWindowAsync($window,$Command)}
    $limit=[datetime]::UtcNow.AddSeconds(10)
    $samples=0
    $previous=''
    do{
        Start-Sleep -Milliseconds 220
        $g=[TestWindow]::Geometry($window,$proc.Id)
        $iconic=[TestWindow]::IsIconic($window)
        $zoomed=[TestWindow]::IsZoomed($window)
        $active=([TestWindow]::GetForegroundWindow() -eq $window)
        $visible=[TestWindow]::Visible($window)
        $size=('{0}x{1}' -f $g[1],$g[2])
        $shown=($visible -and !$iconic -and $g[1] -gt 0 -and $g[2] -gt 0)
        $normal=($shown -and !$zoomed -and $g[0] -eq 1)
        $maximized=($shown -and $zoomed -and $g[0] -eq 3)
        $ok=switch -CaseSensitive ($Step){
            'initial'   {$maximized -and $active}
            'minimize'  {$iconic -and $g[0] -eq 2}
            'restore'   {$normal -or $maximized}
            'normal'    {$normal -and $active}
            'resize'    {$normal -and $active -and $size -cne $InitialSize}
            'maximize'  {$maximized -and $active -and $size -ceq $InitialSize}
            default     {throw 'Unknown surface step'}
        }
        $stamp=('{0}/{1}/{2}/{3}/{4}' -f $g[0],$size,$active,$iconic,$zoomed)
        if(!$ok){$samples=0}elseif($stamp -ceq $previous){$samples++}else{$samples=1}
        $previous=$stamp
    }while($samples -lt 2 -and [datetime]::UtcNow -lt $limit)
    $record=[ordered]@{status='placement';step=$Step;command=$Command;posted=$posted;placement=$g[0]
        client=$size;visible=$visible;foreground=$active;iconic=$iconic;zoomed=$zoomed;stable=$samples}
    Write-View $record
    if(!$posted -or $samples -lt 2){throw 'Window state not confirmed'}
    return $record
}
function Test-ScalePoint([System.Windows.Point]$At) {
    try{
        $hit=[Windows.Automation.AutomationElement]::FromPoint($At)
        for($i=0;$i -lt 4 -and $null -ne $hit;$i++){
            $v=$hit.Current
            if($v.ProcessId -ne $proc.Id){return 'other-process'}
            if($v.ControlType.ProgrammaticName -ceq 'ControlType.Button'){
                if($v.IsEnabled -and !$v.IsOffscreen -and (([string]$v.Name -replace '\s+',' ').Trim()) -ceq 'S5 Scale'){
                    return 'target'
                }
                return 'wrong-button'
            }
            $hit=[Windows.Automation.TreeWalker]::RawViewWalker.GetParent($hit)
        }
        return 'no-button'
    }catch [Windows.Automation.ElementNotAvailableException]{
        return 'redraw'
    }
}
function Test-SurfaceLifecycle {
    $phase='initial'
    try{
        $start=Wait-SurfaceState 'initial' 0
        Wait-Label 'S4 / EXTEND'
        $initial=[TestWindow]::Frame($window)
        if($start.client -cne $initial.Split('/')[0]){throw 'Initial client mismatch'}
        $phase='minimize'
        $null=Wait-SurfaceState 'minimize' 6
        $phase='restore'
        $awake=Wait-SurfaceState 'restore' 9
        # Restoring a minimized maximized window can leave it maximized.
        # MoveWindow is not a substitute for first entering normal state.
        $phase='normal'
        $null=[TestWindow]::SetForegroundWindow($window)
        $normalize=if($awake.zoomed){1}else{0}
        $prior=Wait-SurfaceState 'normal' $normalize
        $phase='resize'
        if(![TestWindow]::SizeTestWindow($window,$proc.Id)){throw 'Owned surface did not resize'}
        $resized=Wait-SurfaceState 'resize' 0 $start.client
        Start-Sleep -Milliseconds 700
        Wait-Label 'S4 / EXTEND'
        $small=[TestWindow]::Frame($window)
        if($prior.client -ceq $resized.client -or $initial.Split('/')[0] -ceq $small.Split('/')[0] -or
           $resized.client -cne $small.Split('/')[0]){
            throw 'Resize not observed'
        }
        $phase='maximize'
        $again=Wait-SurfaceState 'maximize' 3 $start.client
        $ready=($again.zoomed -and $again.client -ceq $start.client)
        if(!$ready){throw 'Maximize not confirmed'}
        Start-Sleep -Milliseconds 850
        $phase='target'
        # Bring a clipped link into view without activating it. The only
        # activation below is a single primary mouse down/up pair.
        $button=Get-StudyButton 'S5 Scale'
        $button.SetFocus()
        Start-Sleep -Milliseconds 850
        $limit=[datetime]::UtcNow.AddSeconds(6)
        $rect=@(Get-ScaleTarget)
        do{
            Start-Sleep -Milliseconds 350
            $second=@(Get-ScaleTarget)
            $settled=($rect.Count -eq 4 -and ($rect -join ',') -ceq ($second -join ','))
            $rect=$second
        }while(!$settled -and [datetime]::UtcNow -lt $limit)
        if(!$settled){throw 'Moving pointer target'}
        $x=[int]($rect[0]+$rect[2]/2)
        $y=[int]($rect[1]+$rect[3]/2)
        $sample=[int]($rect[0]+$rect[2]*0.75)
        $baseFill=@([TestWindow]::StudyFill($window,$proc.Id,$sample,$y))
        $phase='move'
        if(![TestWindow]::MoveToStudy($window,$proc.Id,$x,$y)){throw 'Target not on the test surface'}
        Start-Sleep -Milliseconds 450
        $phase='hit'
        $after=@(Get-ScaleTarget)
        $point=[System.Windows.Point]::new($x,$y)
        $limit=[datetime]::UtcNow.AddSeconds(4)
        do{
            $hitState=Test-ScalePoint $point
            if($hitState -ceq 'target' -or $hitState -cin @('other-process','wrong-button')){break}
            Start-Sleep -Milliseconds 240
        }while([datetime]::UtcNow -lt $limit)
        $onButton=($hitState -ceq 'target')
        $onSurface=[TestWindow]::CursorOnStudy($window,$proc.Id,$x,$y)
        $nowRect=@(Get-ScaleTarget)
        $stable=(($rect -join ',') -ceq ($after -join ',') -and ($rect -join ',') -ceq ($nowRect -join ','))
        $hover=@([TestWindow]::StudyFill($window,$proc.Id,$sample,$y))
        $from=Get-RouteState
        $beforeClick=[TestWindow]::Frame($window)
        Write-View ([ordered]@{status='pointer-ready';target='S5 Scale';rect=$rect;point=@($x,$y);stable=$stable
           maximized=$ready;owned=$onSurface;button=$onButton;hit=$hitState;rest=$baseFill;hover=$hover;before=$from;surface=$beforeClick})
        if(!$stable -or !$onSurface -or !$onButton -or !$from.extend -or $from.scale -or
            $beforeClick.Split('/')[0] -cne $initial.Split('/')[0]){throw 'Pointer target not established'}
        $phase='click'
        if((Test-ScalePoint $point) -cne 'target'){throw 'Pointer target changed'}
        $sent=[TestWindow]::ClickStudy($window,$proc.Id,$x,$y)
        Write-View ([ordered]@{status='pointer';method='SendInput';sent=$sent})
        if($sent -ne 2){throw 'Incomplete mouse action'}
        $phase='route'
        Wait-Label 'S5 / SCALE'
        # The accessibility tree can change before the compositor displays
        # the first post-resize frame. Wait for both on this one activation.
        $limit=[datetime]::UtcNow.AddSeconds(6)
        do{
            Start-Sleep -Milliseconds 250
            $to=Get-RouteState
            $last=[TestWindow]::Frame($window)
            $changed=(!$to.extend -and $to.scale -and $last -cne $initial -and $last -cne $beforeClick -and
                $last.Split('/')[0] -ceq $initial.Split('/')[0])
        }while(!$changed -and [datetime]::UtcNow -lt $limit)
        if(!$changed){throw 'Surface unchanged'}
        Write-View ([ordered]@{status='lifecycle';first=$initial;resized=$small;frame=$last;minimized=$true;route='S5 Scale';after=$to})
    }catch{
        Write-View ([ordered]@{status='lifecycle-error';phase=$phase;line=$_.InvocationInfo.ScriptLineNumber})
        if($phase -ceq 'route'){
            try{
                $current=Get-RouteState
                Write-View ([ordered]@{status='route-error';route=$current;surface=[TestWindow]::Frame($window)})
            }catch{
                Write-View ([ordered]@{status='route-error';route='unavailable'})
            }
        }
        throw
    }finally{
        $restored=[TestWindow]::RestorePointer($window,$proc.Id)
        Write-View ([ordered]@{status='pointer-restore';ok=$restored})
    }
    if(!$restored){throw 'Pointer restoration not confirmed'}
}

function Test-DecisionReview {
    $identity=$env:NTW_REVIEW_ID
    if($identity -cnotmatch '^[a-f0-9]{64}$'){throw 'Missing review binding'}
    $landing=@{warehouse='S2 / EXPLAIN';population='S3 / COMPARE';policy='S4 / EXTEND'}[$suite]
    $op=if($suite -ceq 'policy'){'Reopen case'}else{'Reopen'}
    $confirmation=@{warehouse='Saved review';population='Saved bytes, result, map and next check verified.';policy='SOURCE'}[$suite]
    $tag=if($suite -ceq 'policy'){'Input '+$identity.Substring(0,12)}else{$identity.Substring(0,16)}
    Wait-Label $landing
    Test-StudyFile $op 'folder' $suite $confirmation
    Wait-Label $tag
    if($suite -ceq 'warehouse'){Wait-Label 'Complete evaluation'}
    $goal=@{warehouse='Warehouse';population='Cohort comparison';policy='Cloud and receivers'}[$suite]
    $limit=[datetime]::UtcNow.AddSeconds(10)
    do{
        Start-Sleep -Milliseconds 550
        $texts=@()
        foreach($item in @(Get-StudyItems)){
            try{
                $v=$item.Current
                if($v.ProcessId -eq $proc.Id -and $v.ControlType.ProgrammaticName -ceq 'ControlType.Text'){
                    $text=([string]$v.Name -replace '\s+',' ').Trim()
                    if($text){$texts+=$text}
                }
            }catch [Windows.Automation.ElementNotAvailableException]{}
        }
        $decision=''
        if($suite -ceq 'policy'){
            foreach($text in $texts){
                if($text -cmatch '^Grade \u00B7 (Clear|Hold|Block)$'){$decision=$Matches[1]}
            }
        }else{
            for($ix=0;$ix -lt $texts.Count-1;$ix++){
                if($texts[$ix] -ceq $goal -and $texts[$ix+1] -cin @('Clear','Hold','Block')){
                    $decision=$texts[$ix+1]
                    break
                }
            }
        }
        $bound=($tag -cin $texts -and $goal -cin $texts)
        if($decision -and $bound){break}
    }while([datetime]::UtcNow -lt $limit)
    Write-View ([ordered]@{status='decision';area=$suite;identity=$tag;label=$goal;bound=$bound;verdict=$decision;
                 frame=[TestWindow]::Frame($window);headings=@($texts|Where-Object {$_ -cin @('Warehouse','Clear','Hold','Block','Isolation','Cohort comparison','Cloud and receivers','Compare policies','Population')})})
    if(!$bound -or !$decision){throw 'No rendered verdict for the selected review'}
}
$exe=Join-Path $base 'NetworkTwin.exe'
Write-View ([ordered]@{status='startup';mode=$expectedMode;desktop=(Get-ModuleSha $exe)
           bundled=@(@('opengl32.dll','libgallium_wgl.dll')|Where-Object {Test-Path -LiteralPath (Join-Path $base $_)})})
$trial=New-Object Diagnostics.ProcessStartInfo
$trial.FileName=$exe
$trial.WorkingDirectory=$spot
$trial.UseShellExecute=$false
$trial.EnvironmentVariables.Remove('NTW_REVIEW_ID')
if($suite -in @('scale','room','save','open')){$trial.Arguments='--scale'}
if($suite -in @('compare','population')){$trial.Arguments='--compare'}
if($suite -in @('explain','warehouse')){$trial.Arguments='--explain'}
if($suite -ceq 'timing'){$trial.Arguments='--native-vsync'}
if($expectedMode -ceq 'software'){$trial.Arguments=('--glow '+$trial.Arguments).Trim()}
Write-View ([ordered]@{status='arguments';arguments=$trial.Arguments})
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
    $detail=Get-StartupEvidence $errors.Result
    Write-View ([ordered]@{mode=$env:NTW_MODE; status='exited'; code=$proc.ExitCode; detail=$detail})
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
     graphics=@($proc.Modules|Where-Object {$_.ModuleName -in @('d3d12.dll','d3d10warp.dll','d3dcompiler_47.dll','dxgi.dll')}|ForEach-Object {$_.ModuleName.ToLowerInvariant()})
     name=$node.Current.Name; winTitle=[TestWindow]::Title($window); audioDevices=[TestWindow]::waveOutGetNumDevs(); dpi=[TestWindow]::GetDpiForWindow($window)
     active=([TestWindow]::GetForegroundWindow() -eq $window); session=$proc.SessionId
     renderer=@($proc.Modules|Where-Object { $_.ModuleName -in @('opengl32.dll','libgallium_wgl.dll') }|ForEach-Object {[ordered]@{name=$_.ModuleName;location=($_.FileName.StartsWith("$base\"));sha=(Get-ModuleSha $_.FileName)}})}
 Write-View $screen
 if(!$screen.active -or $screen.winTitle -cne 'Network Twin'){throw 'Foreground application required'}
 Start-Sleep -Milliseconds 1400
 if($suite -cin @('stock','plain-copy')){
    Wait-Label 'S4 / EXTEND'
    return
 }
 if($expectedMode -ceq 'software' -and $screen.renderer.Count -ne 2){throw 'Missing test renderer'}
 $index=ConvertFrom-Json '{"S2":["Translation path","Compare policies","Restore policy","Decision strategy","Orders incident","Request timeline","Connection reuse","Joint capacity","Service delivery","Work order","Flow forecast"],"S3":["Cohort comparison","Saved questions","Inventory and intent","Port moves","Shared resources","Transitions","Decision strategy","Waves and recovery","Service history","Incident history","Guided investigation","Recipient ledger","Change review"],"S4":["Incident review","Recovery clock","Inventory cuts","Reader profiles","Operation receipts","Service evidence","Signal history","Coverage priorities","Cloud and receivers","Minimal replay","Client journeys"]}'
 if($suite -ceq 'timing'){
    Test-SurfaceLifecycle
 }elseif($suite -cin @('warehouse','population','policy')){
    Test-DecisionReview
 }elseif($suite -ceq 'routes'){
    Wait-Label 'S4 / EXTEND'
    foreach($item in $index.S4){Invoke-StudyChoice 'S4' $item @($item)}
    Invoke-StudyChoice 'route' 'S5 Scale' @('S5 / SCALE')
    Invoke-StudyChoice 'route' 'S4 Extend' @('S4 / EXTEND')
    Invoke-StudyChoice 'route' 'S3 Compare' @('S3 / COMPARE')
 }elseif($suite -ceq 'compare'){
    Wait-Label 'S3 / COMPARE'
    foreach($item in $index.S3){
        $answers=@($item)
        if($item -eq 'Transitions'){$answers=@('Checkpoints only','Continuous protection')}
        if($item -eq 'Decision strategy'){$answers=@('Decision strategy','Single attempt','Fixed action','Action robustness','Possible outcome')}
        Invoke-StudyChoice 'S3' $item $answers
    }
    Invoke-StudyChoice 'route' 'S2 Explain' @('S2 / EXPLAIN')
 }elseif($suite -ceq 'explain'){
    Wait-Label 'S2 / EXPLAIN'
    foreach($item in $index.S2){Invoke-StudyChoice 'S2' $item @($item)}
    Invoke-StudyChoice 'route' 'S1 Evidence' @('WORKSPACE','PUBLIC EXERCISES')
    Invoke-StudyChoice 'route' 'S2 Explain' @('S2 / EXPLAIN')
 }elseif($suite -ceq 'scale'){
    Wait-Label 'S5 / SCALE'
    if(![TestWindow]::Press($window,$proc.Id,117,0)){throw 'Finder key not sent'}
    Wait-Label 'Find a control'
    if(![TestWindow]::Press($window,$proc.Id,27,0)){throw 'Escape key not sent'}
    Start-Sleep -Milliseconds 550
    foreach($item in @('Shared procedures','Child transfers','Retention','Capacity planning','Intake & recovery',
                       'Query deadlines','Bulk progress','Successor proof','Publication & recovery')){
        Invoke-StudyChoice 'S5' $item @($item)
    }
    Test-Record
    Invoke-StudyChoice 'route' 'S4 Extend' @('S4 / EXTEND')
 }elseif($suite -ceq 'room'){
    Wait-Label 'S5 / SCALE'
    Invoke-StudyChoice 'session' 'Live session' @('SESSION ID')
    Invoke-StudyChoice 'session' 'Create session' @('0 of 19 steps attempted')
    Invoke-StudyChoice 'session' 'Advance one step' @('1 of 19 steps attempted')
    $ids=@()
    foreach($el in @(Get-StudyItems)){
        $row=$el.Current
        if($row.ProcessId -eq $proc.Id -and $row.Name -cmatch '^review-[0-9]{13}$'){$ids+=$row.Name}
    }
    $ids=@($ids|Sort-Object -Unique)
    if($ids.Count -ne 1){throw 'Ambiguous room'}
    $cli=Join-Path $base 'twin.exe'
    $id=$ids[0]
    $prior=& $cli scale room status $id --json | ConvertFrom-Json
    if($LASTEXITCODE -ne 0 -or $prior.name -cne $id -or $prior.cursor -ne 1 -or $prior.revision -cnotmatch '^[a-f0-9]{64}$'){throw 'Unexpected prior state'}
    $next=& $cli scale room next $id --if-revision $prior.revision --json | ConvertFrom-Json
    if($LASTEXITCODE -ne 0 -or $next.name -cne $id -or $next.cursor -ne 2 -or $next.revision -ceq $prior.revision){throw 'CLI did not advance'}
    Write-View ([ordered]@{status='room';ids=$ids;revision=$next.revision})
    Invoke-StudyChoice 'session' 'Refresh' @('2 of 19 steps attempted')
    Invoke-StudyChoice 'session' 'Return to review' @('Publication & recovery')
 }elseif($suite -ceq 'save'){
    Wait-Label 'S5 / SCALE'
    Test-StudyFile 'Save input' 'save' 'input.json' 'Saved the reviewed input. Open input can replay this exact JSON.'
    Test-StudyFile 'Export report' 'save' 'report.json' 'Report exported. Verify report compares it byte for byte.'
 }elseif($suite -ceq 'open'){
    Wait-Label 'S5 / SCALE'
    Invoke-StudyChoice 'before-open' 'Bulk progress' @('Bulk progress')
    Test-StudyFile 'Open input' 'open' 'input.json' 'Choose an option: Opened input'
    Test-StudyFile 'Verify report' 'open' 'report.json' 'Report bytes match this review. External authority remains unverified.'
    Test-Record
 }
 Write-View ([ordered]@{status='finished';suite=$suite;foreground=([TestWindow]::GetForegroundWindow() -eq $window)})
}finally{
 if(!$proc.HasExited){
    $null=$proc.CloseMainWindow()
    if(!$proc.WaitForExit(6000)){
        $proc.Kill()
        $null=$proc.WaitForExit(3000)
        Write-View @{status='forced-close'}
    }
 }
 if($proc.HasExited){
    $runtime=[string]$errors.Result
    $markers=@([regex]::Matches($runtime,'(?m)^NT_RENDERER=(dx12-cpu|dx12-hardware|dx12-other|glow)\r?$') |
        ForEach-Object {$_.Groups[1].Value})
    $why=@([regex]::Matches($runtime,'NT_RENDERER_RETRY=dx12-to-glow reason=(adapter|device|surface|window-handle)') |
        ForEach-Object {$_.Groups[1].Value})
    Write-View ([ordered]@{status='presentation';selected=$markers;retried=$runtime.Contains('NT_RENDERER_RETRY=');reasons=$why})
    Write-View @{status='exit';code=$proc.ExitCode}
 }
 $proc.Dispose()
}
