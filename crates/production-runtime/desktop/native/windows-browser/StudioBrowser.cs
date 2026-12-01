using System;
using System.IO;
using System.Threading.Tasks;
using System.Collections.Generic;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

class StudioBrowser : Form {
    readonly TabControl tabs = new TabControl { Dock = DockStyle.Fill };
    readonly TextBox address = new TextBox { Dock = DockStyle.Fill };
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
    WebView2 Current { get {return tabs.SelectedTab==null?null:(WebView2)tabs.SelectedTab.Controls[0];} }
    void DropTab(WebView2 view) {
        if(view==null)return;
        if(view==monkey){monkey=null;Emit(new {type="closed"});}
        var tab=(TabPage)view.Parent;tabs.TabPages.Remove(tab);tab.Dispose();
        if(tabs.TabCount==0)Hide();
    }
    public StudioBrowser(string path) {
        profile=path; Text="Producer Studio Browser"; Width=1000;Height=730;
        var bar=new TableLayoutPanel{Dock=DockStyle.Top,Height=36,ColumnCount=5};
        foreach(string label in new[]{"Back","Forward","+","Close tab"}){
            var b=new Button{Text=label,AutoSize=true};bar.Controls.Add(b);
            b.Click+=async (s,e)=>{if(label=="+" )await Add(false,"https://producer.dev");else if(label=="Close tab")DropTab(Current);
                else if(Current!=null && label=="Back" && Current.CanGoBack)Current.GoBack();
                else if(Current!=null && label=="Forward" && Current.CanGoForward)Current.GoForward();};
        }
        bar.ColumnStyles.Add(new ColumnStyle());bar.ColumnStyles.Add(new ColumnStyle());bar.ColumnStyles.Add(new ColumnStyle());bar.ColumnStyles.Add(new ColumnStyle());bar.ColumnStyles.Add(new ColumnStyle(SizeType.Percent,100));
        bar.Controls.Add(address);Controls.Add(tabs);Controls.Add(bar);
        tabs.SelectedIndexChanged+=(s,e)=>address.Text=Current==null?"":Convert.ToString(Current.Source);
        address.KeyDown+=(s,e)=>{if(e.KeyCode!=Keys.Enter || Current==null)return;Uri u;
            if(Uri.TryCreate(address.Text.Contains("://")?address.Text:"https://"+address.Text,UriKind.Absolute,out u) && (u.Scheme=="https"||u.Scheme=="http"))Current.Source=u;e.SuppressKeyPress=true;};
        VisibleChanged+=(s,e)=>Emit(new {visible=Visible});
        backstage.Tick+=async (s,e)=>{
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
                    if(match && monkey!=null)tabs.SelectedTab=(TabPage)monkey.Parent;
                    else if(match || tabs.TabCount==0)await Add(match,match?"https://www.monkey.app":"https://producer.dev");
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
        var tab=new TabPage(match?"Monkey":"Browser");var web=new WebView2{Dock=DockStyle.Fill};
        tab.Controls.Add(web);tabs.TabPages.Add(tab);tabs.SelectedTab=tab;
        await web.EnsureCoreWebView2Async(environment);
        var core=web.CoreWebView2;
        core.Settings.AreHostObjectsAllowed=false;
        core.DocumentTitleChanged+=(s,e)=>tab.Text=core.DocumentTitle;
        core.SourceChanged+=(s,e)=>{if(Current==web)address.Text=core.Source;if(match && !Trusted(core.Source))Emit(new {type="pending",id=0});};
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
    [STAThread] static void Main(string[] args){Application.EnableVisualStyles();Application.Run(new StudioBrowser(args[0]));}
}
