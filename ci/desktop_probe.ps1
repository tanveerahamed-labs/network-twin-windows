# Readiness of the disposable VM, never an application acceptance result.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_REPOSITORY_ID -ne '1509603043' -or
    $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch' -or $env:GITHUB_REF -ne 'refs/heads/main' -or
    (Get-Content -LiteralPath $env:GITHUB_EVENT_PATH -Raw|ConvertFrom-Json).repository.private -ne $true) {
    throw 'Only the private disposable Windows runner is supported.'
}
Add-Type -AssemblyName System.Windows.Forms,System.Drawing,UIAutomationTypes,UIAutomationClient,WindowsBase
$refs=@("System.dll","System.Drawing.dll","System.Windows.Forms.dll",
    [System.Windows.Automation.AutomationElement].Assembly.Location,
    [System.Windows.Automation.ControlType].Assembly.Location,[System.Windows.Rect].Assembly.Location)
Add-Type -ReferencedAssemblies $refs -TypeDefinition @'
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using System.Windows.Automation;

public static class DesktopTest {
    [DllImport("user32.dll")] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desk);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")] static extern int ChoosePixelFormat(IntPtr dc, ref Pfd format);
    [DllImport("gdi32.dll")] static extern bool SetPixelFormat(IntPtr dc,int n,ref Pfd format);
    [DllImport("opengl32.dll")] static extern IntPtr wglCreateContext(IntPtr dc);
    [DllImport("opengl32.dll")] static extern bool wglMakeCurrent(IntPtr dc,IntPtr c);
    [DllImport("opengl32.dll")] static extern bool wglDeleteContext(IntPtr c);
    [DllImport("opengl32.dll")] static extern IntPtr glGetString(uint code);
    [StructLayout(LayoutKind.Sequential, Size=40)]
    struct Pfd { public ushort size,version; public uint flags; public byte kind, bits; }
    public static bool input, foreground, tab, invoked, pixel, automation;
    public static string gl="unavailable",renderer="unavailable",issue="";
    static void Pump(int ms) {
        var t=System.Diagnostics.Stopwatch.StartNew();
        while(t.ElapsedMilliseconds<ms) { Application.DoEvents(); Thread.Sleep(15); }
    }
    static void GraphicsVersion(IntPtr hwnd){
        IntPtr dc=GetDC(hwnd);
        IntPtr rc=IntPtr.Zero;
        try{
            Pfd f=new Pfd {size=40,version=1,flags=0x25,kind=0,bits=24};
            int n=ChoosePixelFormat(dc, ref f);
            if(n>0 && SetPixelFormat(dc,n,ref f)){
                rc=wglCreateContext(dc);
                if(rc!=IntPtr.Zero && wglMakeCurrent(dc,rc)){
                    gl=Marshal.PtrToStringAnsi(glGetString(0x1F02));
                    renderer=Marshal.PtrToStringAnsi(glGetString(0x1F01));
                }
            }
        }finally{
            if(rc!=IntPtr.Zero){ wglMakeCurrent(IntPtr.Zero, IntPtr.Zero); wglDeleteContext(rc); }
            ReleaseDC(hwnd,dc);
        }
    }
    public static void Run(){
        IntPtr desk=OpenInputDesktop(0,false,1);
        input=desk!=IntPtr.Zero;
        if(input) CloseDesktop(desk);
        if(!Environment.UserInteractive || !input) return;
        using(Form f=new Form()){
            f.Text="Network Twin synthetic capability test";
            f.ClientSize=new Size(340,180);
            f.StartPosition=FormStartPosition.CenterScreen;
            f.BackColor=Color.FromArgb(38,89,142);
            var a=new Button {Text="First",TabIndex=0,Location=new Point(30,40)};
            var b=new Button {Text="Second",TabIndex=1,Location=new Point(160,40)};
            b.Click+=delegate{invoked=true;};
            f.Controls.Add(a); f.Controls.Add(b); f.Show(); f.Activate(); a.Focus(); Pump(650);
            IntPtr h=f.Handle;
            foreground=GetForegroundWindow()==h;
            if(foreground){
                using(var p=new Bitmap(1,1)){
                    using(var g=Graphics.FromImage(p)) g.CopyFromScreen(f.PointToScreen(new Point(100,120)),Point.Empty,new Size(1,1));
                    pixel=p.GetPixel(0,0).ToArgb()==f.BackColor.ToArgb();
                }
                if(GetForegroundWindow()==h) SendKeys.SendWait("{TAB}");
                Pump(250); tab=b.Focused;
                if(tab && GetForegroundWindow()==h) SendKeys.SendWait(" ");
                Pump(250);
            }
            var t=new Thread(new ThreadStart(delegate{
                try { var root=AutomationElement.FromHandle(h);
                    var found=root.FindFirst(TreeScope.Descendants,new PropertyCondition(AutomationElement.NameProperty,"Second"));
                    automation=found!=null && found.Current.ControlType==ControlType.Button;
                } catch(Exception e) { issue=e.GetType().Name; }
            }));
            t.IsBackground=true; t.SetApartmentState(ApartmentState.MTA); t.Start();
            for(int i=0;i<80 && t.IsAlive;i++) Pump(50);
            if(t.IsAlive) issue="automation timeout";
            GraphicsVersion(h);
            f.Close();
        }
    }
}
'@
$failure=''
try { [DesktopTest]::Run() } catch { $failure=$_.Exception.GetBaseException().GetType().Name }
$evidence=[ordered]@{
    session=[Diagnostics.Process]::GetCurrentProcess().SessionId
    interactive=[Environment]::UserInteractive
    remote=[Windows.Forms.SystemInformation]::TerminalServerSession
    width=[Windows.Forms.SystemInformation]::VirtualScreen.Width
    height=[Windows.Forms.SystemInformation]::VirtualScreen.Height
    input=[DesktopTest]::input; foreground=[DesktopTest]::foreground
    tab=[DesktopTest]::tab; invoked=[DesktopTest]::invoked
    painted=[DesktopTest]::pixel; uia=[DesktopTest]::automation
    opengl=[DesktopTest]::gl; renderer=[DesktopTest]::renderer
    issue=[DesktopTest]::issue; failure=$failure
    narrator=Test-Path -LiteralPath "$env:WINDIR\System32\Narrator.exe"
    localMesa=@(@("C:\msys64\mingw64\bin\opengl32.dll","C:\msys64\ucrt64\bin\opengl32.dll","C:\mingw64\bin\opengl32.dll")|Where-Object {Test-Path -LiteralPath $_})
}
Write-Host ("NT DESKPROBE "+($evidence|ConvertTo-Json -Depth 3 -Compress))
