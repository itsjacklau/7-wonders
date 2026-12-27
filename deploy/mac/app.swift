// The Mac app: starts the server of the game and shows it in a window. app.sh builds it.
import Cocoa
import WebKit

final class App: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    var window: NSWindow!
    var web: WKWebView!
    var server: Process?
    var wifi = false
    let data = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("7 Wonders")

    func applicationDidFinishLaunching(_: Notification) {
        makeMenu()
        let settings = WKWebViewConfiguration()
        settings.mediaTypesRequiringUserActionForPlayback = []
        web = WKWebView(frame: .zero, configuration: settings)
        web.navigationDelegate = self
        web.uiDelegate = self
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800), styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = "7 Wonders"
        window.minSize = NSSize(width: 390, height: 560)
        window.contentView = web
        window.appearance = NSAppearance(named: .aqua)
        window.backgroundColor = NSColor(red: 0.96, green: 0.965, blue: 0.973, alpha: 1)
        window.center()
        window.setFrameAutosaveName("game")
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        start()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_: NSApplication) -> Bool { true }
    func applicationWillTerminate(_: Notification) { stop() }

    // -- the server

    func start(port: Int = 47173) {
        let game = Process(), output = Pipe()
        game.executableURL = Bundle.main.resourceURL!.appendingPathComponent("seven-wonders")
        game.arguments = ["--port", String(port), "--data", data.path, "--attached"] + (wifi ? ["--lan"] : [])
        game.standardInput = Pipe()
        game.standardOutput = output
        game.standardError = output
        var said = ""
        output.fileHandleForReading.readabilityHandler = { from in
            let text = String(decoding: from.availableData, as: UTF8.self)
            DispatchQueue.main.async {
                guard game === self.server, !text.isEmpty else { return }
                let before = said
                said += text
                let ready = self.wifi ? "Control-C" : "on this computer."
                if !before.contains(ready), said.contains(ready) { self.show(said) }
            }
        }
        game.terminationHandler = { _ in
            DispatchQueue.main.async {
                guard game === self.server else { return }
                // Something else may use the port. 0 takes any free one.
                if port != 0 { return self.start(port: 0) }
                self.tell("The game stopped.", said)
                NSApp.terminate(nil)
            }
        }
        server = game
        do { try game.run() } catch {
            tell("The game could not start.", error.localizedDescription)
            NSApp.terminate(nil)
        }
    }

    func stop() {
        let game = server
        server = nil
        game?.terminate()
        game?.waitUntilExit()
    }

    func show(_ said: String) {
        let addresses = said.split(whereSeparator: \.isWhitespace).filter { $0.hasPrefix("http://") }.map(String.init)
        web.load(URLRequest(url: URL(string: addresses[0])!))
        if wifi { tell("People on your Wi-Fi can join", "They open \(addresses.last!) in a browser. macOS may ask whether to allow this.") }
    }

    @objc func changeWifi(_ item: NSMenuItem) {
        wifi.toggle()
        item.state = wifi ? .on : .off
        stop()
        start()
    }

    // -- what a browser does for a page

    func tell(_ title: String, _ text: String) {
        let box = NSAlert()
        box.messageText = title
        box.informativeText = text
        box.runModal()
    }

    /// Other sites open in the browser.
    func webView(_: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        if action.shouldPerformDownload { return decisionHandler(.download) }
        guard let url = action.request.url, let host = url.host, action.targetFrame?.isMainFrame ?? true, host != "127.0.0.1" else { return decisionHandler(.allow) }
        NSWorkspace.shared.open(url)
        decisionHandler(.cancel)
    }

    func webView(_: WKWebView, createWebViewWith _: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures _: WKWindowFeatures) -> WKWebView? {
        if let url = action.request.url { NSWorkspace.shared.open(url) }
        return nil
    }

    func webView(_: WKWebView, navigationAction _: WKNavigationAction, didBecome download: WKDownload) { download.delegate = self }

    func download(_: WKDownload, decideDestinationUsing _: URLResponse, suggestedFilename name: String, completionHandler: @escaping (URL?) -> Void) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = name
        panel.beginSheetModal(for: window) { answer in
            if answer == .OK, let url = panel.url { try? FileManager.default.removeItem(at: url) } // the panel asked
            completionHandler(answer == .OK ? panel.url : nil)
        }
    }

    func webView(_: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame _: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.beginSheetModal(for: window) { completionHandler($0 == .OK ? panel.urls : nil) }
    }

    // -- the menu

    func makeMenu() {
        let bar = NSMenu()
        func menu(_ title: String, _ items: [NSMenuItem]) {
            let entry = NSMenuItem(), list = NSMenu(title: title)
            items.forEach(list.addItem)
            entry.submenu = list
            bar.addItem(entry)
        }
        func item(_ title: String, _ action: Selector, _ key: String, _ target: AnyObject? = nil) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
            item.target = target
            return item
        }
        menu("7 Wonders", [
            item("Let People on This Wi-Fi Join", #selector(changeWifi), "", self), .separator(),
            item("Hide 7 Wonders", #selector(NSApplication.hide), "h"), item("Quit 7 Wonders", #selector(NSApplication.terminate), "q"),
        ])
        menu("Edit", [
            item("Undo", Selector(("undo:")), "z"), item("Redo", Selector(("redo:")), "Z"), .separator(),
            item("Cut", #selector(NSText.cut), "x"), item("Copy", #selector(NSText.copy(_:)), "c"),
            item("Paste", #selector(NSText.paste), "v"), item("Select All", #selector(NSText.selectAll), "a"),
        ])
        menu("View", [
            item("Back", #selector(WKWebView.goBack(_:)), "["), item("Forward", #selector(WKWebView.goForward(_:)), "]"),
            item("Reload", #selector(WKWebView.reload(_:)), "r"), .separator(),
            item("Enter Full Screen", #selector(NSWindow.toggleFullScreen), "f"),
        ])
        menu("Window", [item("Minimize", #selector(NSWindow.performMiniaturize), "m"), item("Close", #selector(NSWindow.performClose), "w")])
        NSApp.mainMenu = bar
    }
}

let app = App()
NSApplication.shared.delegate = app
NSApplication.shared.setActivationPolicy(.regular)
NSApplication.shared.run()
