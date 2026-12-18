import AppKit

/// Farben und Schrift im Stil von ZenPost Studio: warmes Papier, dunkle Tinte,
/// Tabak als Akzent, Monospace-Schrift.
enum Theme {
    static let paper = NSColor(srgbRed: 0.910, green: 0.890, blue: 0.835, alpha: 1)   // #E8E3D5
    static let paperDeep = NSColor(srgbRed: 0.831, green: 0.812, blue: 0.741, alpha: 1) // #D4CFBD
    static let ink = NSColor(srgbRed: 0.118, green: 0.114, blue: 0.106, alpha: 1)      // #1E1D1B
    static let inkSoft = NSColor(srgbRed: 0.353, green: 0.337, blue: 0.298, alpha: 1)  // #5A564C
    static let accent = NSColor(srgbRed: 0.690, green: 0.537, blue: 0.353, alpha: 1)   // #B0895A
    static let rule = NSColor(srgbRed: 0.118, green: 0.114, blue: 0.106, alpha: 0.14)

    static func mono(_ size: CGFloat, _ weight: NSFont.Weight = .regular) -> NSFont {
        .monospacedSystemFont(ofSize: size, weight: weight)
    }
}

/// Knopf, der sich selbst zeichnet: ruhig im Normalzustand, leicht getönt beim
/// Überfahren, dunkle Fläche wenn aktiv.
final class ToolButton: NSButton {
    enum Style { case fill, ring }

    /// Zeichnet den Inhalt: (Fläche, aktiv) – aktiv heißt helle Farbe auf dunklem Grund.
    var painter: (NSRect, Bool) -> Void = { _, _ in }
    var style: Style = .fill
    var onFill: NSColor = Theme.ink
    var isOn = false { didSet { if isOn != oldValue { needsDisplay = true } } }

    private var hovered = false

    convenience init(size: NSSize = NSSize(width: 30, height: 28), target: AnyObject?, action: Selector?) {
        self.init(frame: NSRect(origin: .zero, size: size))
        self.target = target
        self.action = action
        title = ""
        isBordered = false
        setButtonType(.momentaryChange)
        widthAnchor.constraint(equalToConstant: size.width).isActive = true
        heightAnchor.constraint(equalToConstant: size.height).isActive = true
    }

    override func updateTrackingAreas() {
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                       owner: self, userInfo: nil))
    }

    override func mouseEntered(with event: NSEvent) { hovered = true; needsDisplay = true }
    override func mouseExited(with event: NSEvent) { hovered = false; needsDisplay = true }

    override func draw(_ dirtyRect: NSRect) {
        let r = bounds.insetBy(dx: 1, dy: 1)
        let shape = NSBezierPath(roundedRect: r, xRadius: 7, yRadius: 7)
        let pressed = isHighlighted

        switch style {
        case .fill:
            if isOn {
                onFill.setFill(); shape.fill()
            } else if hovered || pressed {
                Theme.ink.withAlphaComponent(pressed ? 0.16 : 0.08).setFill(); shape.fill()
            }
            painter(r, isOn)
        case .ring:
            if hovered || pressed {
                Theme.ink.withAlphaComponent(0.08).setFill(); shape.fill()
            }
            painter(r, false)
            if isOn {
                Theme.ink.setStroke()
                let d = min(r.width, r.height) - 4
                let ring = NSBezierPath(ovalIn: NSRect(x: r.midX - d / 2, y: r.midY - d / 2, width: d, height: d))
                ring.lineWidth = 1.5
                ring.stroke()
            }
        }
    }

    /// Zeichnet ein SF-Symbol mittig in einer Farbe.
    static func drawSymbol(_ name: String, in rect: NSRect, color: NSColor, size: CGFloat = 14) {
        let config = NSImage.SymbolConfiguration(pointSize: size, weight: .regular)
            .applying(.init(paletteColors: [color]))
        guard let img = NSImage(systemSymbolName: name, accessibilityDescription: nil)?
            .withSymbolConfiguration(config) else { return }
        let s = img.size
        img.draw(in: NSRect(x: rect.midX - s.width / 2, y: rect.midY - s.height / 2, width: s.width, height: s.height))
    }

    static func symbol(_ name: String, target: AnyObject?, action: Selector?) -> ToolButton {
        let b = ToolButton(target: target, action: action)
        b.painter = { r, on in drawSymbol(name, in: r, color: on ? Theme.paper : Theme.ink) }
        return b
    }
}

/// Dunkler Reiter an der Seite mit senkrechtem Schriftzug, wie die Tabs in ZenPost.
/// Klick klappt die Werkzeugleiste ein und aus.
final class SideTab: NSView {
    var onClick: () -> Void = {}
    var label = "zenDraw" { didSet { needsDisplay = true } }
    var collapsed = false { didSet { needsDisplay = true } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        toolTip = "Werkzeugleiste ein- oder ausklappen · am Reiter ziehen zum Verschieben"
    }
    required init?(coder: NSCoder) { fatalError() }

    override var mouseDownCanMoveWindow: Bool { false }

    private var downAt: NSPoint?

    override func mouseDown(with event: NSEvent) { downAt = NSEvent.mouseLocation }

    override func mouseDragged(with event: NSEvent) {
        // Reiter ziehen verschiebt die ganze Leiste
        guard let w = window, let start = downAt else { return }
        let now = NSEvent.mouseLocation
        w.setFrameOrigin(NSPoint(x: w.frame.minX + now.x - start.x, y: w.frame.minY + now.y - start.y))
        downAt = now
        moved = true
    }

    private var moved = false

    override func mouseUp(with event: NSEvent) {
        if !moved { onClick() }
        moved = false
        downAt = nil
    }

    override func draw(_ dirtyRect: NSRect) {
        // linke Ecken rund, rechte Kante schließt an die Leiste an
        let r = bounds
        let path = NSBezierPath()
        let rad: CGFloat = 12
        path.move(to: NSPoint(x: r.maxX, y: r.minY))
        path.line(to: NSPoint(x: r.minX + rad, y: r.minY))
        path.appendArc(withCenter: NSPoint(x: r.minX + rad, y: r.minY + rad), radius: rad, startAngle: 270, endAngle: 180, clockwise: true)
        path.line(to: NSPoint(x: r.minX, y: r.maxY - rad))
        path.appendArc(withCenter: NSPoint(x: r.minX + rad, y: r.maxY - rad), radius: rad, startAngle: 180, endAngle: 90, clockwise: true)
        path.line(to: NSPoint(x: r.maxX, y: r.maxY))
        path.close()
        Theme.ink.setFill()
        path.fill()

        // senkrechter Schriftzug, von unten nach oben zu lesen
        let attrs: [NSAttributedString.Key: Any] = [
            .font: Theme.mono(12, .medium),
            .foregroundColor: Theme.paper,
            .kern: 0.6,
        ]
        let text = NSAttributedString(string: label, attributes: attrs)
        let size = text.size()
        NSGraphicsContext.saveGraphicsState()
        let t = NSAffineTransform()
        t.translateX(by: r.midX, yBy: r.midY + 6)
        t.rotate(byDegrees: 90)
        t.concat()
        text.draw(at: NSPoint(x: -size.width / 2, y: -size.height / 2))
        NSGraphicsContext.restoreGraphicsState()

        // kleiner Akzentpunkt unten; Pfeil zeigt, ob ein- oder ausgeklappt
        Theme.accent.setFill()
        NSBezierPath(ovalIn: NSRect(x: r.midX - 2.5, y: r.minY + 14, width: 5, height: 5)).fill()
    }
}

/// Hintergrund der Leiste: Papier, feine dunkle Kante, runde Ecken.
final class PaletteBody: NSView {
    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 14, yRadius: 14)
        Theme.paper.setFill()
        path.fill()
        Theme.ink.withAlphaComponent(0.85).setStroke()
        path.lineWidth = 1
        path.stroke()
    }
}

/// Haarlinie zwischen den Abschnitten.
final class Rule: NSView {
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: 1) }
    override func draw(_ dirtyRect: NSRect) {
        Theme.rule.setFill()
        bounds.fill()
    }
}

/// Kleiner Abschnittstitel in Versalien, wie „STUDIO“ in ZenPost.
func sectionLabel(_ text: String) -> NSTextField {
    let f = NSTextField(labelWithAttributedString: NSAttributedString(string: text.uppercased(), attributes: [
        .font: Theme.mono(8.5, .medium),
        .foregroundColor: Theme.accent,
        .kern: 1.2,
    ]))
    return f
}
