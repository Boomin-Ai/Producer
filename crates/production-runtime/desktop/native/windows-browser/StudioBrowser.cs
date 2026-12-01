using System;
using System.IO;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;
using System.Collections.Generic;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

class StudioBrowser : Form {
    [StructLayout(LayoutKind.Sequential)]
    struct ProcessInfo { public IntPtr Reserved1,Peb,Reserved2,Reserved3,Pid,ParentPid; }
    [StructLayout(LayoutKind.Sequential)]
    struct Rect {public int Left,Top,Right,Bottom;}
    delegate bool EnumWindow(IntPtr hwnd,IntPtr arg);
    [DllImport("ntdll.dll")] static extern int NtQueryInformationProcess(IntPtr process,int kind,out ProcessInfo info,int size,out int written);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumWindow callback,IntPtr arg);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd,StringBuilder name,int limit);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr hwnd);
    [DllImport("user32.dll",SetLastError=true)] static extern IntPtr SetParent(IntPtr hwnd,IntPtr parent);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr hwnd,out Rect rect);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr hwnd,IntPtr after,int x,int y,int width,int height,uint flags);
    static IntPtr StudioWindow() {
        ProcessInfo info;int written;
        if(NtQueryInformationProcess(Process.GetCurrentProcess().Handle,0,out info,Marshal.SizeOf(typeof(ProcessInfo)),out written)!=0)return IntPtr.Zero;
        var parent=Process.GetProcessById(info.ParentPid.ToInt32());
        if(parent.ProcessName!="producer-native-room")return IntPtr.Zero;
        IntPtr result=IntPtr.Zero;
        EnumWindows(delegate(IntPtr hwnd,IntPtr arg){
            uint pid;GetWindowThreadProcessId(hwnd,out pid);
            if(pid!=parent.Id || !IsWindowVisible(hwnd))return true;
            var name=new StringBuilder(128);GetClassName(hwnd,name,128);
            if(name.ToString()!="Window Class")return true;
            Rect rect;if(!GetClientRect(hwnd,out rect) || rect.Right<100 || rect.Bottom<100)return true;
            result=hwnd;return false;
        },IntPtr.Zero);
        return result;
    }
    readonly IntPtr studio;
    protected override CreateParams CreateParams {
        get {var cp=base.CreateParams;
            if(studio!=IntPtr.Zero){
                cp.Parent=studio;
                cp.Style=(cp.Style & ~unchecked((int)0x80cf0000)) | 0x40000000;
                cp.ExStyle &= ~0x40000;
            }
            return cp;
        }
    }
    void FitPanel() {
        Rect r;
        if(!GetClientRect(studio,out r)){Close();return;}
        if(GetParent(Handle)!=studio){
            SetParent(Handle,studio);
            if(GetParent(Handle)!=studio){Close();return;}
            lastBounds=System.Drawing.Rectangle.Empty;
        }
        double scale=GetDpiForWindow(studio)/96.0;
        int inset=(int)Math.Round(6*scale),top=(int)Math.Round(50*scale);
        int width=Math.Max(1,Math.Min(r.Right-2*inset,(int)Math.Round(Math.Min(920*scale,Math.Max(365*scale,r.Right*.58)))));
        int height=Math.Max(1,r.Bottom-top-(int)Math.Round(28*scale));
        var next=new System.Drawing.Rectangle(r.Right-inset-width,top,width,height);
        if(next!=lastBounds){SetWindowPos(Handle,IntPtr.Zero,next.X,next.Y,width,height,0x10);lastBounds=next;}
    }
    System.Drawing.Rectangle lastBounds;
    static readonly Color DockColor=Color.FromArgb(43,43,43), FieldColor=Color.FromArgb(61,61,61), Accent=Color.FromArgb(62,164,228);
    readonly Panel pages=new Panel(),field=new Panel();
    readonly TextBox address=new TextBox{BorderStyle=BorderStyle.None,BackColor=FieldColor,ForeColor=Color.White,AccessibleName="Website address"};
    readonly List<WebView2> views=new List<WebView2>();
    readonly ToolTip tips=new ToolTip();
    WebView2 active;
    Button picker,plus,closeTab,collapse,back,reload;
    [DllImport("user32.dll",CharSet=CharSet.Unicode)]static extern IntPtr SendMessage(IntPtr hwnd,int msg,IntPtr wParam,string text);
    int D(double points){return (int)Math.Round(points*GetDpiForWindow(studio)/96.0);}
    static GraphicsPath RoundBox(RectangleF r,float radius){
        var path=new GraphicsPath();float d=Math.Min(radius*2,Math.Min(r.Width,r.Height));
        path.AddArc(r.X,r.Y,d,d,180,90);path.AddArc(r.Right-d,r.Y,d,d,270,90);
        path.AddArc(r.Right-d,r.Bottom-d,d,d,0,90);path.AddArc(r.X,r.Bottom-d,d,d,90,90);path.CloseFigure();return path;
    }
    Button Tool(string name,Action action){
        var b=new Button{FlatStyle=FlatStyle.Flat,BackColor=DockColor,ForeColor=Color.White,AccessibleName=name,UseVisualStyleBackColor=false};
        b.FlatAppearance.BorderSize=0;tips.SetToolTip(b,name);Controls.Add(b);
        b.Click+=(o,e)=>action();
        b.Paint+=(o,e)=>{
            Graphics g=e.Graphics;g.SmoothingMode=SmoothingMode.AntiAlias;
            g.Clear(DockColor);bool select=b==picker;
            using(var shape=RoundBox(new RectangleF(1,1,b.Width-2,b.Height-2),D(5)))
            using(var brush=new SolidBrush(select?Color.FromArgb(130,130,130):b.ClientRectangle.Contains(b.PointToClient(Cursor.Position))?FieldColor:DockColor))
            using(var edge=new Pen(b.Focused?Accent:Color.FromArgb(72,72,72),1)){
                g.FillPath(brush,shape);g.DrawPath(edge,shape);
            }
            float cx=b.Width/2f,cy=b.Height/2f;
            using(var pen=new Pen(b.Enabled?Color.WhiteSmoke:Color.Gray,Math.Max(1,D(1.3)))){
                pen.StartCap=pen.EndCap=LineCap.Round;
                if(select){
                    TextRenderer.DrawText(g,TabTitle(active),Font,new Rectangle(D(7),0,b.Width-D(30),b.Height),Color.White,TextFormatFlags.VerticalCenter|TextFormatFlags.EndEllipsis|TextFormatFlags.NoPrefix);
                    cx=b.Width-D(10);
                    using(var box=RoundBox(new RectangleF(cx-D(7),cy-D(8),D(14),D(16)),D(3)))using(var blue=new SolidBrush(Accent))g.FillPath(blue,box);
                    g.DrawLines(pen,new[]{new PointF(cx-D(3),cy-D(2)),new PointF(cx,cy-D(5)),new PointF(cx+D(3),cy-D(2))});
                    g.DrawLines(pen,new[]{new PointF(cx-D(3),cy+D(2)),new PointF(cx,cy+D(5)),new PointF(cx+D(3),cy+D(2))});return;
                }
                g.TranslateTransform(cx,cy);float scale=GetDpiForWindow(studio)/96f;g.ScaleTransform(scale,scale);pen.Width=1.25f;
                if(b==plus){g.DrawLine(pen,-5,0,5,0);g.DrawLine(pen,0,-5,0,5);}
                if(b==closeTab){g.DrawLine(pen,-5,-5,5,5);g.DrawLine(pen,5,-5,-5,5);}
                if(b==collapse){g.DrawRectangle(pen,-7,-5,14,10);g.DrawLine(pen,2,-5,2,5);}
                if(b==back)g.DrawLines(pen,new[]{new Point(2,-5),new Point(-3,0),new Point(2,5)});
                if(b==reload){g.DrawArc(pen,-5,-5,10,10,-75,305);g.DrawLines(pen,new[]{new Point(0,-7),new Point(3,-5),new Point(0,-2)});}
            }
        };return b;
    }
    static bool Blank(WebView2 v){return v==null || v.Source==null || v.Source.AbsoluteUri=="about:blank";}
    static string TabTitle(WebView2 v){return Blank(v)?"New tab":String.IsNullOrWhiteSpace(v.CoreWebView2.DocumentTitle)?v.Source.Host:v.CoreWebView2.DocumentTitle;}
    void SelectView(WebView2 view){
        active=view;
        foreach(var v in views)v.Visible=v==view && !Blank(v);
        address.Text=Blank(view)?"":view.Source.AbsoluteUri;
        back.Enabled=view!=null && view.CanGoBack;picker.Invalidate();
        if(Blank(view))address.Focus();else view.Focus();
    }
    void PickTab(){
        var menu=new ContextMenuStrip{ShowImageMargin=false,BackColor=FieldColor,ForeColor=Color.White};
        foreach(var v in views){var item=menu.Items.Add(TabTitle(v));var chosen=v;item.Click+=(o,e)=>SelectView(chosen);}
        menu.Closed+=(o,e)=>menu.Dispose();menu.Show(picker,0,picker.Height);
    }
    void LayoutChrome(){
        if(picker==null || reload==null)return;
        int x=D(8),w=ClientSize.Width-2*x,gap=D(6),button=D(26),h=D(23),y=x;
        int first=Math.Max(1,w-3*(button+gap));picker.SetBounds(x,y,first,h);
        plus.SetBounds(x+first+gap,y,button,h);closeTab.SetBounds(plus.Right+gap,y,button,h);collapse.SetBounds(closeTab.Right+gap,y,button,h);
        y+=h+gap;back.SetBounds(x,y,button,h);reload.SetBounds(back.Right+gap,y,button,h);
        field.SetBounds(reload.Right+gap,y,Math.Max(1,ClientSize.Width-x-reload.Right-gap),h);
        address.SetBounds(D(5),(h-address.PreferredHeight)/2,Math.Max(1,field.Width-D(10)),address.PreferredHeight);
        y+=h+gap;pages.SetBounds(x,y,Math.Max(1,w),Math.Max(1,ClientSize.Height-y-x));
        if(ClientSize.Width>10 && ClientSize.Height>10){using(var box=RoundBox(ClientRectangle,D(10))){var old=Region;Region=new Region(box);if(old!=null)old.Dispose();}}
        Invalidate();
    }
    readonly JavaScriptSerializer json = new JavaScriptSerializer { MaxJsonLength = 1100000 };
    readonly string profile;
    CoreWebView2Environment environment;
    WebView2 monkey;
    readonly Timer backstage = new Timer { Interval=67 };
    bool tickPending;
    static bool Trusted(string url) {
        Uri u;
        return Uri.TryCreate(url,UriKind.Absolute,out u) && u.Scheme=="https" &&
            (u.Host=="monkey.app" || u.Host=="www.monkey.app") && u.IsDefaultPort;
    }
    void Emit(object message) {Console.Out.WriteLine(json.Serialize(message));Console.Out.Flush();}
    WebView2 Current {get{return active;}}
    void DropTab(WebView2 view){
        if(view==null)return;
        if(view==monkey){monkey=null;Emit(new {type="closed"});}
        int i=views.IndexOf(view);views.Remove(view);pages.Controls.Remove(view);view.Dispose();
        SelectView(views.Count==0?null:views[Math.Min(i,views.Count-1)]);
        if(views.Count==0)Hide();
    }
    public StudioBrowser(string path,IntPtr parent) {
        studio=parent;FormBorderStyle=FormBorderStyle.None;ShowInTaskbar=false;AutoScaleMode=AutoScaleMode.None;
        profile=path;Text="Producer Studio Browser";Width=1000;Height=730;BackColor=DockColor;
        Font=new Font("Segoe UI",10f);DoubleBuffered=true;
        Controls.Add(pages);Controls.Add(field);field.BackColor=FieldColor;field.Controls.Add(address);
        address.HandleCreated+=(o,e)=>SendMessage(address.Handle,0x1501,new IntPtr(1),"Enter a website");
        address.GotFocus+=(o,e)=>field.Invalidate();address.LostFocus+=(o,e)=>field.Invalidate();
        field.Paint+=(o,e)=>{using(var pen=new Pen(address.Focused?Accent:Color.FromArgb(98,98,98),address.Focused?D(3):1))e.Graphics.DrawRectangle(pen,1,1,field.Width-3,field.Height-3);};
        Paint+=(o,e)=>{if(Width>10 && Height>10)using(var pathShape=RoundBox(new RectangleF(1,1,ClientSize.Width-2,ClientSize.Height-2),D(10)))using(var pen=new Pen(Color.FromArgb(94,94,94))) {e.Graphics.SmoothingMode=SmoothingMode.AntiAlias;e.Graphics.DrawPath(pen,pathShape);}};
        picker=Tool("Browser tabs",PickTab);
        plus=Tool("New tab",async ()=>await Add(false,null));
        closeTab=Tool("Close tab",()=>DropTab(Current));
        collapse=Tool("Collapse browser",()=>Hide());
        back=Tool("Back",()=>{if(Current!=null && Current.CanGoBack)Current.GoBack();});
        reload=Tool("Reload page",()=>{if(!Blank(Current))Current.Reload();});
        Resize+=(o,e)=>LayoutChrome();LayoutChrome();
        address.KeyDown+=(s,e)=>{if(e.KeyCode!=Keys.Enter || Current==null)return;Uri u;
            if(Uri.TryCreate(address.Text.Contains("://")?address.Text:"https://"+address.Text,UriKind.Absolute,out u) && (u.Scheme=="https"||u.Scheme=="http"))Current.Source=u;e.SuppressKeyPress=true;};
        VisibleChanged+=(s,e)=>Emit(new {visible=Visible});
        backstage.Tick+=async (s,e)=>{
            FitPanel();
            var view=monkey;
            if(tickPending || view==null || view.CoreWebView2==null ||
                (Visible && Current==view) || !Trusted(view.CoreWebView2.Source))return;
            tickPending=true;
            try{await view.ExecuteScriptAsync("window.producerMonkeyTick?.()");}
            catch(InvalidOperationException){/* Tab closed during evaluation. */}
            catch(System.Runtime.InteropServices.COMException){/* Web process exited. */}
            finally{tickPending=false;}
        };
        backstage.Start();
        FormClosed+=(s,e)=>backstage.Dispose();
        Shown+=async (s,e)=>{try{
            FitPanel();
            Directory.CreateDirectory(profile);
            environment=await CoreWebView2Environment.CreateAsync(null,profile);
            while(!IsDisposed){
                string line=await Task.Run(()=>Console.In.ReadLine());
                if(line==null)break;
                var cmd=json.Deserialize<Dictionary<string,object>>(line);
                if(cmd.ContainsKey("end"))break;
                if(cmd.ContainsKey("hide"))Hide();
                if(cmd.ContainsKey("closeMonkey"))DropTab(monkey);
                if(cmd.ContainsKey("open")){
                    bool match=(bool)cmd["open"];Show();Activate();
                    if(match && monkey!=null)SelectView(monkey);
                    else if(match || views.Count==0)await Add(match,match?"https://www.monkey.app":null);
                }
                if(cmd.ContainsKey("action")){
                    int a=Convert.ToInt32(cmd["action"]);uint id=Convert.ToUInt32(cmd["id"]);
                    string result="false";
                    if(monkey!=null && Trusted(monkey.CoreWebView2.Source) && a>=1 && a<=5)
                        result=await monkey.ExecuteScriptAsync("window.producerMonkeyControl?.('"+new[]{"","take","off","next","start","quit"}[a]+"',"+id+") === true");
                    if(result!="true")Emit(new {type="actionFailed",id=id, @event=a>=4?9:a==3?3:5});
                }
            }
        }catch(Exception error){Console.Error.WriteLine(error.Message);Emit(new {type="unavailable"});}finally{Close();}};
    }
    async Task<WebView2> Add(bool match,string url) {
        var web=new WebView2{Dock=DockStyle.Fill,DefaultBackgroundColor=DockColor};
        pages.Controls.Add(web);views.Add(web);
        await web.EnsureCoreWebView2Async(environment);SelectView(web);
        var core=web.CoreWebView2;
        core.Settings.AreHostObjectsAllowed=false;
        core.DocumentTitleChanged+=(s,e)=>picker.Invalidate();
        core.HistoryChanged+=(s,e)=>{if(Current==web)back.Enabled=web.CanGoBack;};
        core.SourceChanged+=(s,e)=>{if(Current==web){address.Text=Blank(web)?"":core.Source;web.Visible=!Blank(web);picker.Invalidate();}if(match && !Trusted(core.Source))Emit(new {type="pending",id=0});};
        core.NewWindowRequested+=async(s,e)=>{var def=e.GetDeferral();try{
            var popup=await Add(false,null);e.NewWindow=popup.CoreWebView2;e.Handled=true;
        }finally{def.Complete();}};
        core.WindowCloseRequested+=(s,e)=>DropTab(web);
        if(match){
            monkey=web;Emit(new {type="opened"});File.WriteAllText(Path.Combine(profile,"monkey-used"),"1");
            core.WebMessageReceived+=(s,e)=>{
                if(web!=monkey || !Trusted(e.Source)||!Trusted(core.Source))return;
                var packet=e.WebMessageAsJson;if(packet.Length>1050000)return;
                var data=json.Deserialize<Dictionary<string,object>>(packet);
                if(data==null || !data.ContainsKey("type") || !data.ContainsKey("id"))return;
                string type=data["type"] as string;
                if(Array.IndexOf(new[]{"ready","searching","pending","match","noCamera","pulse","skipFailed","audio","video"},type)<0)return;
                Console.Out.WriteLine(packet);Console.Out.Flush();
            };
            var script=File.ReadAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory,"monkey.js"))
                .Replace("window.webkit.messageHandlers.monkeyStudio","window.chrome.webview");
            await core.AddScriptToExecuteOnDocumentCreatedAsync(script);
        }
        if(url!=null)core.Navigate(url);
        return web;
    }
    [STAThread] static void Main(string[] args){SetProcessDpiAwarenessContext(new IntPtr(-4));var parent=StudioWindow();if(parent==IntPtr.Zero)return;Application.EnableVisualStyles();Application.Run(new StudioBrowser(args[0],parent));}
}
