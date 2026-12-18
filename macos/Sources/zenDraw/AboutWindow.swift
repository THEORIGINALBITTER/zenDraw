import AppKit
import Darwin

/// „Über zenDraw“ im Stil von ZenPost Studio: dunkle Kopfzeile, Papier, Monospace.
final class AboutWindowController: NSObject, NSWindowDelegate {
    private var window: NSWindow?
    private var memoryLabel: NSTextField?

    var isVisible: Bool { window?.isVisible == true }
    var contentView: NSView? { window?.contentView }

    func show() {
        if window == nil { build() }
        updateMemory()
        NSApp.activate(ignoringOtherApps: true)
        window?.center()
        window?.makeKeyAndOrderFront(nil)
    }

    func close() { window?.orderOut(nil) }

    private func updateMemory() {
        memoryLabel?.attributedStringValue = NSAttributedString(string: Self.memoryLine(), attributes: [
            .font: Theme.mono(11.5), .foregroundColor: Theme.ink])
    }

    // MARK: Aufbau

    private func build() {
        let w = EscWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 100),
                         styleMask: [.titled, .closable, .fullSizeContentView],
                         backing: .buffered, defer: false)
        w.titlebarAppearsTransparent = true
        w.titleVisibility = .hidden
        w.isMovableByWindowBackground = true
        w.backgroundColor = Theme.paper
        w.appearance = NSAppearance(named: .aqua)
        // über der Zeichenebene, die selbst über allen Fenstern liegt
        w.level = NSWindow.Level(rawValue: NSWindow.Level.screenSaver.rawValue + 2)
        w.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        w.isReleasedWhenClosed = false
        w.delegate = self

        let header = AboutHeader()
        header.translatesAutoresizingMaskIntoConstraints = false
        header.heightAnchor.constraint(equalToConstant: 52).isActive = true

        let title = label("zenDraw", Theme.mono(28, .regular), Theme.ink, kern: 1.5)
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0.1"
        let sub = label("Version \(version) · macOS · nativ mit Swift", Theme.mono(11), Theme.inkSoft, kern: 0.3)

        let thought = NSTextField(labelWithAttributedString: {
            let s = NSMutableAttributedString(string: "ZEN GEDANKE  ", attributes: [
                .font: Theme.mono(11, .medium), .foregroundColor: Theme.accent, .kern: 1.0])
            s.append(NSAttributedString(string: "Ein Strich zeigt mehr als tausend Folien.", attributes: [
                .font: Theme.mono(11), .foregroundColor: Theme.ink]))
            return s
        }())

        let about = label("Zeichnen, markieren und zeigen – direkt auf dem Bildschirm, "
                          + "über jeder App. Leicht genug, dass der Mac es nicht merkt.",
                          Theme.mono(11.5), Theme.ink, kern: 0)
        about.maximumNumberOfLines = 0
        about.preferredMaxLayoutWidth = 376

        // Karte „Schlank“ mit dem aktuellen Speicherverbrauch
        let memory = label(Self.memoryLine(), Theme.mono(11.5), Theme.ink, kern: 0)
        memoryLabel = memory
        let card = AboutCard(views: [sectionLabel("Schlank"), memory])

        // Tastenkürzel in zwei Spalten
        let keys: [(String, String)] = [
            ("⌥⌘D", "Zeichnen / Zeiger"), ("Esc", "zurück zum Zeiger"),
            ("V P M", "Auswahl · Stift · Marker"), ("L A R O", "Linie · Pfeil · Rechteck · Ellipse"),
            ("T E", "Text · Radierer"), ("+ −", "Stärke"),
            ("1–6", "Farbe · 6 = Tabak"), ("⌘Z ⇧⌘Z", "Rückgängig · Wiederholen"),
            ("C  ⌥⌘K", "alles löschen"),
        ]
        let rows: [[NSView]] = keys.map { k, v in
            [label(k, Theme.mono(11, .medium), Theme.ink, kern: 0.5), label(v, Theme.mono(11), Theme.inkSoft, kern: 0)]
        }
        let keyGrid = NSGridView(views: rows)
        keyGrid.rowSpacing = 5
        keyGrid.columnSpacing = 16
        keyGrid.column(at: 0).width = 86

        let footer = label("© 2026 zenDraw · schließen mit Esc", Theme.mono(10), Theme.inkSoft, kern: 0.5)

        // Credit: der Name ist der Link zur Webseite
        let link = LinkButton(title: "Denis Bitter", url: URL(string: "https://www.denisbitter.de")!)
        link.onOpen = { [weak self] in self?.close() }  // Fenster schwebt oben, sonst läge der Browser darunter
        let credit = NSStackView(views: [
            label("Coding und Orchestriert by", Theme.mono(11), Theme.inkSoft, kern: 0.3), link,
        ])
        credit.orientation = .horizontal
        credit.spacing = 6

        let body = NSStackView(views: [title, sub, thought, about, card, sectionLabel("Tastenkürzel"), keyGrid, Rule(), credit, footer])
        body.orientation = .vertical
        body.alignment = .leading
        body.spacing = 10
        body.setCustomSpacing(2, after: title)
        body.setCustomSpacing(18, after: sub)
        body.setCustomSpacing(14, after: thought)
        body.setCustomSpacing(16, after: about)
        body.setCustomSpacing(18, after: card)
        body.setCustomSpacing(8, after: body.views[5])
        body.setCustomSpacing(16, after: keyGrid)
        body.setCustomSpacing(14, after: body.views[7])
        body.setCustomSpacing(6, after: credit)
        body.edgeInsets = NSEdgeInsets(top: 22, left: 32, bottom: 20, right: 32)
        card.widthAnchor.constraint(equalToConstant: 376).isActive = true
        body.views[7].widthAnchor.constraint(equalToConstant: 376).isActive = true // Linie

        let root = PaperStack(views: [header, body])
        root.orientation = .vertical
        root.alignment = .leading
        root.spacing = 0
        header.widthAnchor.constraint(equalTo: root.widthAnchor).isActive = true

        let size = root.fittingSize
        w.setContentSize(NSSize(width: 440, height: size.height))
        w.contentView = root
        window = w
    }

    private func label(_ text: String, _ font: NSFont, _ color: NSColor, kern: CGFloat) -> NSTextField {
        NSTextField(labelWithAttributedString: NSAttributedString(string: text, attributes: [
            .font: font, .foregroundColor: color, .kern: kern]))
    }

    /// Aktueller Speicherverbrauch der App (wie „Speicher“ in der Aktivitätsanzeige).
    static func memoryLine() -> String {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        guard kr == KERN_SUCCESS else { return "Speicher gerade: unbekannt" }
        let mb = Double(info.phys_footprint) / 1_048_576
        return String(format: "Speicher gerade: %.0f MB · im Leerlauf 0 %% CPU", mb)
    }

}

/// Fenster, das sich mit Esc schließen lässt.
private final class EscWindow: NSWindow {
    override func cancelOperation(_ sender: Any?) { orderOut(nil) }
}

/// Dunkle Kopfzeile wie bei ZenPost: „禅 zenDraw · Über“.
private final class AboutHeader: NSView {
    override func draw(_ dirtyRect: NSRect) {
        Theme.ink.setFill()
        bounds.fill()
        let s = NSMutableAttributedString(string: "禅 zenDraw", attributes: [
            .font: Theme.mono(12.5), .foregroundColor: Theme.paper, .kern: 0.6])
        s.append(NSAttributedString(string: " · ", attributes: [
            .font: Theme.mono(12.5), .foregroundColor: Theme.paper.withAlphaComponent(0.5)]))
        s.append(NSAttributedString(string: "Über", attributes: [
            .font: Theme.mono(12.5), .foregroundColor: Theme.accent, .kern: 0.6]))
        let size = s.size()
        // Platz links für die Fensterknöpfe lassen
        s.draw(at: NSPoint(x: 84, y: (bounds.height - size.height) / 2 - 1))
    }
}

/// Karte mit dunkler Kante auf etwas dunklerem Papier, wie die Kacheln in ZenPost.
private final class AboutCard: NSView {
    init(views: [NSView]) {
        super.init(frame: .zero)
        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 6
        stack.edgeInsets = NSEdgeInsets(top: 12, left: 14, bottom: 12, right: 14)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }
    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirtyRect: NSRect) {
        let p = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 12, yRadius: 12)
        Theme.paperDeep.withAlphaComponent(0.55).setFill()
        p.fill()
        Theme.ink.withAlphaComponent(0.85).setStroke()
        p.lineWidth = 1
        p.stroke()
    }
}

/// Stapel, der seinen Hintergrund selbst in Papierfarbe malt.
private final class PaperStack: NSStackView {
    override func draw(_ dirtyRect: NSRect) {
        Theme.paper.setFill()
        dirtyRect.fill()
    }
}

/// Text-Link im zenDraw-Stil: Tabak, unterstrichen, Hand-Cursor; öffnet die Adresse im Browser.
private final class LinkButton: NSButton {
    var onOpen: () -> Void = {}
    private var url: URL?

    convenience init(title: String, url: URL) {
        self.init(frame: .zero)
        self.url = url
        isBordered = false
        setButtonType(.momentaryChange)
        attributedTitle = NSAttributedString(string: title, attributes: [
            .font: Theme.mono(11, .medium),
            .foregroundColor: Theme.accent,
            .underlineStyle: NSUnderlineStyle.single.rawValue,
            .kern: 0.3,
        ])
        toolTip = url.absoluteString
        target = self
        action = #selector(open)
    }

    @objc private func open() {
        guard let url else { return }
        onOpen()
        NSWorkspace.shared.open(url)
    }

    override func resetCursorRects() { addCursorRect(bounds, cursor: .pointingHand) }
}
