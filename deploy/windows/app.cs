// The Windows app: starts the server of the game and shows it in a window, with the web view that is part of Windows.
// app.ps1 builds it with the compiler that is part of Windows too, so only C# 5 works here.
using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

[assembly: AssemblyTitle("7 Wonders")]
[assembly: AssemblyProduct("7 Wonders")]

static class App {
  static readonly string Home = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "7 Wonders");

  [STAThread]
  static int Main(string[] args) {
    bool wifi = Array.IndexOf(args, "--lan") >= 0, first;
    using (var one = new Mutex(true, "7 Wonders of " + Environment.UserName, out first)) {
      if (!first) {
        MessageBox.Show("7 Wonders is already open.", "7 Wonders");
        return 0;
      }
      Directory.CreateDirectory(Home);
      string said, address = null;
      // Something else may use the port. 0 takes any free one.
      Process server = Start(47173, wifi, out said, out address) ?? Start(0, wifi, out said, out address);
      if (server == null) {
        MessageBox.Show(said, "The game could not start", MessageBoxButtons.OK, MessageBoxIcon.Error);
        return 1;
      }
      if (wifi) MessageBox.Show("They open this address in a browser:\n\n" + said + "\n\nWindows may ask whether to allow this. Allow it on private networks.", "People on your Wi-Fi can join");
      Show(address);
      if (!server.HasExited) server.Kill();
      GC.KeepAlive(one);
      return 0;
    }
  }

  /// Start the server and wait until it says its address. On Wi-Fi, `said` is the address for the others.
  static Process Start(int port, bool wifi, out string said, out string address) {
    string here = AppDomain.CurrentDomain.BaseDirectory;
    var server = new Process();
    server.StartInfo = new ProcessStartInfo(Path.Combine(here, "seven-wonders.exe"), "--attached --port " + port + (wifi ? " --lan" : "") + " --data \"" + Path.Combine(Home, "data") + "\"") {
      WorkingDirectory = here, UseShellExecute = false, CreateNoWindow = true,
      RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
    };
    said = ""; address = null;
    server.Start();
    for (string line; (line = server.StandardOutput.ReadLine()) != null;) {
      int at = line.IndexOf("http://");
      if (at >= 0) said = line.Substring(at).Split(' ')[0];
      if (at >= 0 && address == null) address = said;
      if (address != null && (!wifi || line.Contains("Control-C"))) {
        // Nobody may stop reading, or the server waits when it has more to say.
        foreach (var rest in new[] { server.StandardOutput, server.StandardError }) {
          var from = rest;
          new Thread(() => from.ReadToEnd()) { IsBackground = true }.Start();
        }
        return server;
      }
    }
    said = server.StandardError.ReadToEnd();
    return null;
  }

  /// Without the web view the game opens in the browser.
  static void Show(string address) {
    try {
      CoreWebView2Environment.GetAvailableBrowserVersionString();
    } catch (WebView2RuntimeNotFoundException) {
      Process.Start(address);
      MessageBox.Show("The game is open in your browser. Select OK when you want to stop it.", "7 Wonders");
      return;
    }
    Application.EnableVisualStyles();
    Application.Run(new Window(address, Path.Combine(Home, "window")));
  }
}

class Window : Form {
  readonly WebView2 web = new WebView2 { Dock = DockStyle.Fill };

  public Window(string address, string folder) {
    Text = "Opening 7 Wonders";
    Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
    AutoScaleMode = AutoScaleMode.Dpi;
    var room = Screen.PrimaryScreen.WorkingArea.Size;
    Size = new Size(Math.Min(1296, room.Width), Math.Min(840, room.Height));
    MinimumSize = new Size(420, 560);
    StartPosition = FormStartPosition.CenterScreen;
    BackColor = web.DefaultBackgroundColor = Color.FromArgb(245, 246, 248);
    Controls.Add(web);
    Load += async delegate {
      try {
        await web.EnsureCoreWebView2Async(await CoreWebView2Environment.CreateAsync(null, folder));
      } catch (Exception problem) {
        MessageBox.Show(problem.Message, "The game could not open its window");
        Close();
        return;
      }
      // Other sites open in the browser.
      web.CoreWebView2.NewWindowRequested += (sender, e) => { e.Handled = true; Process.Start(e.Uri); };
      web.CoreWebView2.NavigationStarting += (sender, e) => {
        if (!e.Uri.StartsWith("http") || new Uri(e.Uri).Host == "127.0.0.1") return;
        e.Cancel = true;
        Process.Start(e.Uri);
      };
      web.CoreWebView2.DocumentTitleChanged += delegate { Text = web.CoreWebView2.DocumentTitle; };
      web.Source = new Uri(address);
    };
  }
}
