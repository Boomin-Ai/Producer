using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

// Isolated public profile reader. It has no access to the operator browser's cookies.
sealed class ReviewCollector : Form {
    readonly WebView2 page = new WebView2 { Dock=DockStyle.Fill };
    readonly Timer poll = new Timer { Interval=900 };
    readonly Stopwatch lifetime = Stopwatch.StartNew();
    readonly JavaScriptSerializer json = new JavaScriptSerializer { MaxJsonLength=2*1024*1024 };
    bool reading;
    protected override bool ShowWithoutActivation { get { return true; } }
    protected override CreateParams CreateParams {
        get { var cp = base.CreateParams; cp.ExStyle |= 0x08000080; return cp; }
    }
    public ReviewCollector(string profile, string handle) {
        ShowInTaskbar=false; Opacity=0; FormBorderStyle=FormBorderStyle.None;
        StartPosition=FormStartPosition.Manual; Location=new Point(-20000,-20000); Size=new Size(1024,768);
        Controls.Add(page);
        Shown += async delegate {
            try {
                if (!System.Text.RegularExpressions.Regex.IsMatch(handle, @"^[a-z0-9._]{1,24}$")) { Close(); return; }
                string path="/@"+handle;
                string script=File.ReadAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory,"review-profile.js"))
                    .Replace("__REVIEW_HANDLE__",json.Serialize(handle));
                var environment=await CoreWebView2Environment.CreateAsync(null,profile);
                await page.EnsureCoreWebView2Async(environment);
                var core=page.CoreWebView2;
                core.IsMuted=true;
                core.NavigationStarting += (s,e) => {
                    Uri uri;
                    e.Cancel=!Uri.TryCreate(e.Uri,UriKind.Absolute,out uri) || uri.Scheme!="https" ||
                        !uri.IsDefaultPort || uri.Host!="www.tiktok.com" ||
                        !String.Equals(uri.AbsolutePath.TrimEnd('/'),path,StringComparison.OrdinalIgnoreCase);
                };
                core.PermissionRequested += (s,e) => e.State=CoreWebView2PermissionState.Deny;
                core.NewWindowRequested += (s,e) => e.Handled=true;
                core.DownloadStarting += (s,e) => e.Cancel=true;
                core.Navigate("https://www.tiktok.com"+path);
                poll.Tick += async delegate {
                    if (reading) return;
                    if (lifetime.Elapsed.TotalMinutes >= 5) { Close(); return; }
                    reading=true;
                    try {
                        var sample=await core.ExecuteScriptAsync(script);
                        if (!String.IsNullOrEmpty(sample) && sample!="null" && sample.Length < 2*1024*1024)
                            Console.WriteLine(sample);
                    } catch (Exception) { Close(); }
                    finally { reading=false; }
                };
                poll.Start();
            } catch (Exception) { Close(); }
        };
        FormClosed += (s,e) => { poll.Stop(); poll.Dispose(); page.Dispose(); };
    }
}
