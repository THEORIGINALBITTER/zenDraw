import AppKit
import Carbon

/// Auf welchen Bildschirmen gezeichnet wird.
enum DisplayChoice: Equatable {
    case all
    case one(CGDirectDisplayID)

    private static let key = "displayChoice"

    static func load() -> DisplayChoice {
        let raw = UserDefaults.standard.integer(forKey: key)
        return raw == 0 ? .all : .one(CGDirectDisplayID(raw))
    }

    func save() {
        switch self {
        case .all: UserDefaults.standard.set(0, forKey: Self.key)
        case let .one(id): UserDefaults.standard.set(Int(id), forKey: Self.key)
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate, CanvasDelegate, NSMenuDelegate {
    /// Eine Zeichenebene je Bildschirm. Bleibt erhalten, wenn der Bildschirm
    /// abgewählt wird, damit die Zeichnungen beim Zurückwechseln noch da sind.
    private struct Overlay {
        let window: OverlayWindow
        let canvas: CanvasView
    }

    private var overlays: [CGDirectDisplayID: Overlay] = [:]
    private var activeID: CGDirectDisplayID?
    private var choice = DisplayChoice.load()

    private var palette: PalettePanel!
    private var statusItem: NSStatusItem!

    // Gemeinsamer Stil für alle Bildschirme
    private let colors: [NSColor] = [.systemRed, .systemBlue, .systemGreen, .systemYellow, .black, Theme.accent]  // 6 = Markenfarbe Tabak
    private var colorIndex = 0
    private var tool: Tool = .pen
    private var widthLevels: [Tool: Int] = [:]
    private var widthLevel: Int { widthLevels[tool] ?? 1 }

    private var modeButton: ToolButton!
    private var displayButton: ToolButton!
    private var toolButtons: [ToolButton] = []
    private var colorButtons: [ToolButton] = []
    private var widthButtons: [ToolButton] = []
    private var paletteBody: PaletteBody!
    private var sideTab: SideTab!
    private var paletteCollapsed = false
    private var drawMenuItem: NSMenuItem!
    private let displayMenu = NSMenu(title: "Bildschirm")

    private var isDrawing = false
    private let about = AboutWindowController()

    func applicationDidFinishLaunching(_ notification: Notification) {
        displayMenu.delegate = self
        buildStatusItem()
        buildPalette()
        registerHotKeys()

        NotificationCenter.default.addObserver(
            self, selector: #selector(screensChanged),
            name: NSApplication.didChangeScreenParametersNotification, object: nil)

        syncOverlays()

        if let n = ProcessInfo.processInfo.environment["ZENDRAW_DEMO"], let count = Int(n) {
            activeCanvas?.addDemoStrokes(count: count, pointsPerStroke: 60)
        }
        setDrawing(false)

        // Nur zur Prüfung: Werkzeugleiste als PNG speichern (offen, im Zeichenmodus, eingeklappt)
        if let dir = ProcessInfo.processInfo.environment["ZENDRAW_SNAPSHOT"] {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [self] in
                snapshotPalette(to: "\(dir)/palette.png")
                setDrawing(true)
                snapshotPalette(to: "\(dir)/palette-zeichnen.png")
                toggleCollapse()
                snapshotPalette(to: "\(dir)/palette-eingeklappt.png")
                about.show()
                if let v = about.contentView, let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) {
                    v.cacheDisplay(in: v.bounds, to: rep)
                    try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: "\(dir)/about.png"))
                }
                NSApp.terminate(nil)
            }
        }
    }

    private func snapshotPalette(to path: String) {
        guard let v = palette.contentView,
              let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
        v.cacheDisplay(in: v.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
    }

    // MARK: Bildschirme

    private func displayID(_ s: NSScreen) -> CGDirectDisplayID {
        (s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value ?? 0
    }

    /// Bildschirme, auf denen gerade gezeichnet werden soll.
    private var targetScreens: [NSScreen] {
        switch choice {
        case .all:
            return NSScreen.screens
        case let .one(id):
            if let s = NSScreen.screens.first(where: { displayID($0) == id }) { return [s] }
            // gewählter Bildschirm abgesteckt: auf den Hauptbildschirm ausweichen
            return [NSScreen.screens.first ?? NSScreen.main!]
        }
    }

    private var visibleOverlays: [Overlay] {
        targetScreens.compactMap { overlays[displayID($0)] }
    }

    private var activeCanvas: CanvasView? {
        if let id = activeID, let o = overlays[id] { return o.canvas }
        return visibleOverlays.first?.canvas
    }

    /// Legt für jeden gewählten Bildschirm eine Zeichenebene an (oder holt die
    /// vorhandene zurück) und blendet die übrigen aus.
    private func syncOverlays() {
        let targets = targetScreens
        let ids = Set(targets.map(displayID))

        for s in targets {
            let id = displayID(s)
            if let o = overlays[id] {
                o.window.setFrame(s.frame, display: true)
            } else {
                let canvas = CanvasView(frame: NSRect(origin: .zero, size: s.frame.size))
                canvas.delegate = self
                let window = OverlayWindow(screen: s)
                window.contentView = canvas
                overlays[id] = Overlay(window: window, canvas: canvas)
                applyStyle(to: canvas)
            }
            overlays[id]!.window.orderFrontRegardless()
        }
        for (id, o) in overlays where !ids.contains(id) {
            o.canvas.drawingEnabled = false
            o.window.ignoresMouseEvents = true
            o.window.orderOut(nil)
        }
        if activeID == nil || !ids.contains(activeID!) {
            activeID = targets.first.map(displayID)
        }
        placePalette(onto: targets)
        setDrawing(isDrawing)
    }

    @objc private func screensChanged() { syncOverlays() }

    @objc private func selectDisplay(_ item: NSMenuItem) {
        choice = item.tag == 0 ? .all : .one(CGDirectDisplayID(item.tag))
        choice.save()
        syncOverlays()
    }

    @objc private func showDisplayMenu(_ sender: NSButton) {
        displayMenu.popUp(positioning: nil, at: NSPoint(x: sender.bounds.maxX + 4, y: sender.bounds.maxY), in: sender)
    }

    /// Menü wird bei jedem Öffnen neu gebaut, damit an- und abgesteckte Bildschirme stimmen.
    func menuNeedsUpdate(_ menu: NSMenu) {
        guard menu === displayMenu else { return }
        menu.removeAllItems()
        let all = menu.addItem(withTitle: "Alle Bildschirme", action: #selector(selectDisplay(_:)), keyEquivalent: "")
        all.tag = 0
        all.state = choice == .all ? .on : .off
        all.target = self
        menu.addItem(.separator())
        for (i, s) in NSScreen.screens.enumerated() {
            let id = displayID(s)
            let size = "\(Int(s.frame.width)) × \(Int(s.frame.height))"
            let item = menu.addItem(withTitle: "\(i + 1): \(s.localizedName) (\(size))",
                                    action: #selector(selectDisplay(_:)), keyEquivalent: "")
            item.tag = Int(id)
            item.state = choice == .one(id) ? .on : .off
            item.target = self
        }
    }

    // MARK: Modus

    private func setDrawing(_ on: Bool) {
        isDrawing = on
        let visible = visibleOverlays
        for o in visible {
            o.window.ignoresMouseEvents = !on
            o.canvas.drawingEnabled = on
        }
        if on {
            NSApp.activate(ignoringOtherApps: true)
            // Tastatur geht an den Bildschirm, auf dem die Maus gerade ist
            let mouse = NSEvent.mouseLocation
            let target = visible.first(where: { $0.window.frame.contains(mouse) })
                ?? activeID.flatMap { overlays[$0] } ?? visible.first
            if let t = target {
                t.window.makeKeyAndOrderFront(nil)
                t.window.makeFirstResponder(t.canvas)
                activeID = displayID(t.window.screen ?? NSScreen.screens[0])
            }
        }
        for o in visible { o.window.orderFrontRegardless() }
        palette?.orderFrontRegardless()

        modeButton?.isOn = on
        modeButton?.needsDisplay = true
        modeButton?.toolTip = on ? "Zeichnen aktiv – klicken für Zeiger (Esc)" : "Zeiger aktiv – klicken zum Zeichnen (⌥⌘D)"
        drawMenuItem?.title = on ? "Zum Zeiger wechseln" : "Zeichnen"
        statusItem?.button?.image = symbol(on ? "pencil.tip.crop.circle.fill" : "pencil.tip.crop.circle", "zenDraw")
    }

    @objc private func toggleDrawing() { setDrawing(!isDrawing) }

    // MARK: Stil (gilt für alle Bildschirme)

    private func applyStyle(to c: CanvasView) {
        c.tool = tool
        c.color = colors[colorIndex]
        c.widthLevels = widthLevels
    }

    private func applyStyleEverywhere() {
        for o in overlays.values { applyStyle(to: o.canvas) }
        refreshPaletteState()
    }

    func canvasRequestsPointerMode() { setDrawing(false) }

    func canvasDidBecomeActive(_ canvas: CanvasView) {
        if let (id, _) = overlays.first(where: { $0.value.canvas === canvas }) { activeID = id }
    }

    func canvasSelectColor(index: Int) {
        guard colors.indices.contains(index) else { return }
        colorIndex = index
        applyStyleEverywhere()
    }

    func canvasSelectTool(_ t: Tool) {
        tool = t
        applyStyleEverywhere()
    }

    func canvasSelectWidth(level: Int) {
        widthLevels[tool] = min(max(level, 0), tool.widths.count - 1)
        applyStyleEverywhere()
    }

    // MARK: Werkzeugleiste

    private func buildPalette() {
        palette = PalettePanel()
        palette.appearance = NSAppearance(named: .aqua)

        modeButton = ToolButton(target: self, action: #selector(toggleDrawing))
        modeButton.onFill = Theme.accent
        modeButton.painter = { [weak self] r, on in
            ToolButton.drawSymbol(self?.isDrawing == true ? "scribble.variable" : "cursorarrow", in: r,
                                  color: on ? Theme.paper : Theme.ink)
        }
        modeButton.toolTip = "Zeichnen oder Zeiger (⌥⌘D)"
        displayButton = ToolButton.symbol("display.2", target: self, action: #selector(showDisplayMenu(_:)))
        displayButton.toolTip = "Bildschirm wählen: alle oder einen bestimmten"

        toolButtons = Tool.allCases.enumerated().map { i, t in
            let b = ToolButton.symbol(t.symbol, target: self, action: #selector(pickTool(_:)))
            b.tag = i
            b.toolTip = t.title
            return b
        }

        let widthNames = ["dünn", "mittel", "dick", "sehr dick"]
        let diameters: [CGFloat] = [3, 5, 8, 12]
        widthButtons = (0..<4).map { i in
            let b = ToolButton(target: self, action: #selector(pickWidth(_:)))
            b.tag = i
            b.toolTip = "Stärke \(widthNames[i]) (+ / −), bei Text die Schriftgröße"
            b.painter = { r, on in
                (on ? Theme.paper : Theme.ink).setFill()
                let d = diameters[i]
                NSBezierPath(ovalIn: NSRect(x: r.midX - d / 2, y: r.midY - d / 2, width: d, height: d)).fill()
            }
            return b
        }

        colorButtons = colors.indices.map { i in
            let b = ToolButton(target: self, action: #selector(pickColor(_:)))
            b.tag = i
            b.style = .ring
            b.toolTip = "Farbe \(i + 1)"
            let c = colors[i]
            b.painter = { r, _ in
                let dot = NSBezierPath(ovalIn: NSRect(x: r.midX - 7, y: r.midY - 7, width: 14, height: 14))
                c.setFill(); dot.fill()
                Theme.ink.withAlphaComponent(0.25).setStroke(); dot.lineWidth = 0.75; dot.stroke()
            }
            return b
        }

        let undoButton = ToolButton.symbol("arrow.uturn.backward", target: self, action: #selector(undo))
        undoButton.toolTip = "Rückgängig (⌘Z)"
        let redoButton = ToolButton.symbol("arrow.uturn.forward", target: self, action: #selector(redo))
        redoButton.toolTip = "Wiederholen (⇧⌘Z)"
        let clearButton = ToolButton.symbol("trash", target: self, action: #selector(clearAll))
        clearButton.toolTip = "Alles löschen (C), lässt sich rückgängig machen"
        let infoButton = ToolButton.symbol("info.circle", target: self, action: #selector(showAbout))
        infoButton.toolTip = "Über zenDraw"

        let content = NSStackView(views: [
            sectionLabel("Modus"), grid([modeButton, displayButton]), rule(),
            sectionLabel("Werkzeug"), grid(toolButtons), rule(),
            sectionLabel("Stärke"), grid(widthButtons), rule(),
            sectionLabel("Farbe"), grid(colorButtons), rule(),
            grid([undoButton, redoButton, clearButton, infoButton]),
        ])
        content.orientation = .vertical
        content.alignment = .leading
        content.spacing = 7
        content.edgeInsets = NSEdgeInsets(top: 14, left: 11, bottom: 12, right: 11)
        for v in content.views where v is NSTextField { content.setCustomSpacing(4, after: v) }

        // Leiste aus Reiter (links) und Papierfläche, Größen von Hand gesetzt,
        // damit sich die Leiste sauber einklappen lässt.
        let bodySize = content.fittingSize  // messen, bevor der Inhalt eingehängt wird
        paletteBody = PaletteBody(frame: NSRect(origin: .zero, size: bodySize))
        paletteBody.addSubview(content)
        content.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: paletteBody.leadingAnchor),
            content.trailingAnchor.constraint(equalTo: paletteBody.trailingAnchor),
            content.topAnchor.constraint(equalTo: paletteBody.topAnchor),
            content.bottomAnchor.constraint(equalTo: paletteBody.bottomAnchor),
        ])

        let tabW: CGFloat = 30, tabH: CGFloat = 104, tabTop: CGFloat = 18
        let container = NSView(frame: NSRect(x: 0, y: 0, width: tabW - 1 + bodySize.width, height: bodySize.height))
        paletteBody.frame = NSRect(x: tabW - 1, y: 0, width: bodySize.width, height: bodySize.height)
        paletteBody.autoresizingMask = [.minYMargin]
        sideTab = SideTab(frame: NSRect(x: 0, y: bodySize.height - tabTop - tabH, width: tabW, height: tabH))
        sideTab.autoresizingMask = [.minYMargin]
        sideTab.onClick = { [weak self] in self?.toggleCollapse() }
        container.addSubview(paletteBody)
        container.addSubview(sideTab)  // Reiter liegt über der Kante der Leiste

        palette.setContentSize(container.frame.size)  // erst Fenstergröße, dann Inhalt einhängen
        palette.contentView = container
        refreshPaletteState()
    }

    /// Klappt die Leiste auf den Reiter zusammen; die Oberkante bleibt stehen.
    private func toggleCollapse() {
        paletteCollapsed.toggle()
        sideTab.collapsed = paletteCollapsed
        let f = palette.frame
        let full = NSSize(width: sideTab.frame.width - 1 + paletteBody.frame.width, height: paletteBody.frame.height)
        let size = paletteCollapsed
            ? NSSize(width: sideTab.frame.width, height: 18 + sideTab.frame.height)
            : full
        paletteBody.isHidden = paletteCollapsed
        palette.setFrame(NSRect(x: f.minX, y: f.maxY - size.height, width: size.width, height: size.height), display: true)
        palette.invalidateShadow()
    }

    /// Holt die Werkzeugleiste auf einen gewählten Bildschirm, falls sie woanders liegt.
    private func placePalette(onto screens: [NSScreen]) {
        guard let palette, let first = screens.first else { return }
        let alreadyThere = screens.contains { $0.frame.intersects(palette.frame) } && palette.frame.origin != .zero
        if !alreadyThere {
            let f = first.visibleFrame
            palette.setFrameOrigin(NSPoint(x: f.minX + 16, y: f.midY - palette.frame.height / 2))
        }
        palette.orderFrontRegardless()
    }

    private func refreshPaletteState() {
        for (i, b) in toolButtons.enumerated() { b.isOn = Tool.allCases[i] == tool }
        for (i, b) in colorButtons.enumerated() { b.isOn = i == colorIndex }
        for (i, b) in widthButtons.enumerated() { b.isOn = i == widthLevel }
    }

    @objc private func pickWidth(_ sender: NSButton) {
        canvasSelectWidth(level: sender.tag)
        if !isDrawing { setDrawing(true) }
    }

    @objc private func pickTool(_ sender: NSButton) {
        canvasSelectTool(Tool.allCases[sender.tag])
        if !isDrawing { setDrawing(true) }
    }

    @objc private func pickColor(_ sender: NSButton) {
        canvasSelectColor(index: sender.tag)
        if !isDrawing { setDrawing(true) }
    }

    @objc private func undo() { activeCanvas?.undo() }
    @objc private func redo() { activeCanvas?.redo() }
    @objc private func clearAll() { for o in visibleOverlays { o.canvas.clear() } }
    @objc private func showAbout() {
        if isDrawing { setDrawing(false) }  // Fenster soll bedienbar sein, nicht die Zeichenebene
        about.show()
    }

    @objc private func togglePalette() {
        palette.isVisible ? palette.orderOut(nil) : palette.orderFrontRegardless()
    }

    // MARK: Menüleiste

    private func buildStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        let menu = NSMenu()
        drawMenuItem = menu.addItem(withTitle: "Zeichnen", action: #selector(toggleDrawing), keyEquivalent: "")
        menu.addItem(withTitle: "Rückgängig", action: #selector(undo), keyEquivalent: "")
        menu.addItem(withTitle: "Alles löschen", action: #selector(clearAll), keyEquivalent: "")
        menu.addItem(withTitle: "Werkzeugleiste ein/aus", action: #selector(togglePalette), keyEquivalent: "")
        let displayItem = menu.addItem(withTitle: "Bildschirm", action: nil, keyEquivalent: "")
        menu.setSubmenu(displayMenu, for: displayItem)
        menu.addItem(.separator())
        let info = menu.addItem(withTitle: "⌥⌘D Zeichnen/Zeiger · ⌥⌘K Löschen", action: nil, keyEquivalent: "")
        info.isEnabled = false
        menu.addItem(.separator())
        menu.addItem(withTitle: "Über zenDraw", action: #selector(showAbout), keyEquivalent: "")
        menu.addItem(withTitle: "zenDraw beenden", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        for item in menu.items where item.action != nil && item.action != #selector(NSApplication.terminate(_:)) {
            item.target = self
        }
        statusItem.menu = menu
    }

    // MARK: Tastenkürzel

    private func registerHotKeys() {
        let mods = cmdKey | optionKey
        HotKeys.shared.register(keyCode: kVK_ANSI_D, modifiers: mods, id: 1) { [weak self] in self?.toggleDrawing() }
        HotKeys.shared.register(keyCode: kVK_ANSI_K, modifiers: mods, id: 2) { [weak self] in self?.clearAll() }
    }

    // MARK: Hilfen

    private func symbol(_ name: String, _ label: String) -> NSImage? {
        NSImage(systemSymbolName: name, accessibilityDescription: label)
    }

    private func rule() -> NSView {
        let r = Rule()
        r.widthAnchor.constraint(equalToConstant: 64).isActive = true
        return r
    }

    /// Ordnet Knöpfe in zwei Spalten an.
    private func grid(_ items: [NSView]) -> NSGridView {
        var rows: [[NSView]] = []
        for i in stride(from: 0, to: items.count, by: 2) {
            let right: NSView = i + 1 < items.count ? items[i + 1] : NSGridCell.emptyContentView
            rows.append([items[i], right])
        }
        let g = NSGridView(views: rows)
        g.rowSpacing = 4
        g.columnSpacing = 4
        return g
    }
}
