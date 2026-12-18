import AppKit

protocol CanvasDelegate: AnyObject {
    func canvasRequestsPointerMode()
    func canvasSelectColor(index: Int)
    func canvasSelectTool(_ tool: Tool)
    func canvasSelectWidth(level: Int)
    func canvasDidBecomeActive(_ canvas: CanvasView)
}

/// Zeichenfläche. Zeichnet nur bei Eingaben und dann nur den veränderten
/// Ausschnitt (dirty rect). Im Leerlauf passiert nichts.
final class CanvasView: NSView, NSTextFieldDelegate {
    weak var delegate: CanvasDelegate?

    var tool: Tool = .pen {
        didSet {
            guard tool != oldValue else { return }
            commitText()
            deselect()
            window?.invalidateCursorRects(for: self)
        }
    }
    var color: NSColor = .systemRed

    /// Gewählte Stufe je Werkzeug (Index in Tool.widths), Start: mittel.
    var widthLevels: [Tool: Int] = [:]
    var widthLevel: Int { widthLevels[tool] ?? 1 }
    var currentWidth: CGFloat { tool.widths[widthLevel] }

    var drawingEnabled = false {
        didSet {
            if !drawingEnabled { commitText() }
            needsDisplay = true
            window?.invalidateCursorRects(for: self)
        }
    }

    // Zustand
    private var marks: [Mark] = []
    private var undoStack: [[Mark]] = []   // Schnappschüsse; Pfade werden geteilt, nicht kopiert
    private var redoStack: [[Mark]] = []
    private let undoLimit = 100

    private var freehand: Freehand?
    private var shapeStart: CGPoint?
    private var shapePreview: Mark?
    private var erasedSomething = false
    private var editor: NSTextField?

    // Auswahl und Verschieben
    private var selected: Int?
    private var dragLast: CGPoint?
    private var beforeMove: [Mark]?

    // Fast unsichtbarer Schleier: Klicks im Zeichenmodus landen auch auf "leeren" Stellen bei uns.
    private let veil = NSColor(white: 0, alpha: 0.004).cgColor
    private let frameColor = NSColor(srgbRed: 0.690, green: 0.537, blue: 0.353, alpha: 0.75).cgColor  // Tabak, wie Theme.accent

    override var isOpaque: Bool { false }
    override var acceptsFirstResponder: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    // MARK: Zeichnen

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.setBlendMode(.copy)
        ctx.setFillColor(drawingEnabled ? veil : NSColor.clear.cgColor)
        ctx.fill(dirtyRect)
        ctx.setBlendMode(.normal)

        if drawingEnabled {
            ctx.setStrokeColor(frameColor)
            ctx.setLineWidth(4)
            ctx.stroke(bounds.insetBy(dx: 2, dy: 2))
        }

        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        for m in marks where m.bounds.intersects(dirtyRect) {
            m.draw(in: ctx)
        }
        if let f = freehand {
            ctx.setStrokeColor(f.color)
            ctx.setLineWidth(f.width)
            ctx.addPath(f.path)
            ctx.strokePath()
        }
        shapePreview?.draw(in: ctx)

        if drawingEnabled, let i = selected, marks.indices.contains(i) {
            ctx.setStrokeColor(NSColor.controlAccentColor.cgColor)
            ctx.setLineWidth(1.5)
            ctx.setLineDash(phase: 0, lengths: [6, 4])
            ctx.stroke(marks[i].bounds.insetBy(dx: -4, dy: -4))
            ctx.setLineDash(phase: 0, lengths: [])
        }
    }

    private func selectionRect(_ m: Mark) -> CGRect { m.bounds.insetBy(dx: -8, dy: -8) }

    private func deselect() {
        guard let i = selected else { return }
        selected = nil
        if marks.indices.contains(i) { setNeedsDisplay(selectionRect(marks[i])) }
    }

    /// Verschiebt das ausgewählte Element und zeichnet nur alte und neue Stelle neu.
    private func moveSelected(dx: CGFloat, dy: CGFloat) {
        guard let i = selected, marks.indices.contains(i) else { return }
        let old = selectionRect(marks[i])
        marks[i] = marks[i].moved(dx: dx, dy: dy)
        setNeedsDisplay(old.union(selectionRect(marks[i])))
    }

    // MARK: Maus

    override func mouseDown(with event: NSEvent) {
        guard drawingEnabled else { return }
        // Bei mehreren Bildschirmen: dieser wird der aktive (Tastatur, Rückgängig)
        if window?.isKeyWindow == false {
            window?.makeKey()
            window?.makeFirstResponder(self)
        }
        delegate?.canvasDidBecomeActive(self)
        let p = convert(event.locationInWindow, from: nil)
        if editor != nil {
            commitText()
            if tool == .text { return } // Klick daneben beendet nur die Eingabe
        }

        switch tool {
        case .select:
            // oberstes Element unter dem Zeiger wählen (kleine Toleranz für dünne Striche)
            let hit = marks.lastIndex(where: { $0.hit(p, radius: 6) })
            if hit != selected { deselect() }
            selected = hit
            if let i = hit {
                setNeedsDisplay(selectionRect(marks[i]))
                dragLast = p
                beforeMove = marks
            }
        case .pen, .highlighter:
            var f = Freehand(color: color.withAlphaComponent(tool.alpha).cgColor, width: currentWidth)
            f.append(p)
            freehand = f
            setNeedsDisplay(f.lastSegmentRect)
        case .line, .arrow, .rect, .ellipse:
            shapeStart = p
        case .eraser:
            checkpoint()
            erasedSomething = false
            erase(at: p)
        case .text:
            beginText(at: p)
        }
    }

    override func mouseDragged(with event: NSEvent) {
        guard drawingEnabled else { return }
        let p = convert(event.locationInWindow, from: nil)

        if let last = dragLast {
            moveSelected(dx: p.x - last.x, dy: p.y - last.y)
            dragLast = p
        } else if freehand != nil {
            freehand!.append(p)
            setNeedsDisplay(freehand!.lastSegmentRect)
        } else if let a = shapeStart {
            let old = shapePreview?.bounds ?? .null
            let path = Shapes.path(tool, from: a, to: p, width: currentWidth,
                                   constrain: event.modifierFlags.contains(.shift))
            shapePreview = .path(path, width: currentWidth, color: color.cgColor)
            setNeedsDisplay(old.union(shapePreview!.bounds))
        } else if tool == .eraser {
            erase(at: p)
        }
    }

    override func mouseUp(with event: NSEvent) {
        if dragLast != nil {
            // nur wenn wirklich verschoben wurde, einen Rückgängig-Schritt anlegen
            if let before = beforeMove, let i = selected, before[i].bounds != marks[i].bounds {
                undoStack.append(before)
                if undoStack.count > undoLimit { undoStack.removeFirst() }
                redoStack.removeAll()
            }
            dragLast = nil
            beforeMove = nil
        } else if let f = freehand {
            add(f.mark)
            freehand = nil
        } else if shapeStart != nil {
            if let m = shapePreview, m.bounds.width > 4 || m.bounds.height > 4 {
                add(m)
            } else if let m = shapePreview {
                setNeedsDisplay(m.bounds)
            }
            shapeStart = nil
            shapePreview = nil
        } else if tool == .eraser, !erasedSomething {
            _ = undoStack.popLast() // nichts gelöscht: Schnappschuss verwerfen
        }
    }

    private func erase(at p: CGPoint) {
        let radius = tool.widths[widthLevel]
        guard let i = marks.lastIndex(where: { $0.hit(p, radius: radius) }) else { return }
        let removed = marks.remove(at: i)
        erasedSomething = true
        setNeedsDisplay(removed.bounds)
    }

    // MARK: Text

    private func textFont(size: CGFloat) -> NSFont { .systemFont(ofSize: size, weight: .medium) }

    private func beginText(at p: CGPoint) {
        let font = textFont(size: currentWidth)
        let lineHeight = ceil(NSLayoutManager().defaultLineHeight(for: font))
        let f = NSTextField(string: "")
        f.isBordered = false
        f.drawsBackground = false
        f.focusRingType = .none
        f.font = font
        f.textColor = color
        f.placeholderString = "Text …"
        f.delegate = self
        f.frame = NSRect(x: p.x, y: p.y - lineHeight / 2, width: max(120, lineHeight * 4), height: lineHeight + 2)
        addSubview(f)
        window?.makeFirstResponder(f)
        editor = f
    }

    func controlTextDidChange(_ obj: Notification) {
        guard let f = editor else { return }
        let w = (f.stringValue as NSString).size(withAttributes: [.font: f.font!]).width
        f.frame.size.width = min(max(120, w + 24), bounds.maxX - f.frame.minX)
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy sel: Selector) -> Bool {
        if sel == #selector(NSResponder.insertNewline(_:)) { commitText(); return true }
        if sel == #selector(NSResponder.cancelOperation(_:)) { cancelText(); return true }
        return false
    }

    /// Übernimmt den eingegebenen Text als Element und entfernt das Eingabefeld.
    func commitText() {
        guard let f = editor else { return }
        editor = nil
        let s = f.stringValue.trimmingCharacters(in: .whitespaces)
        let frame = f.frame
        f.removeFromSuperview()
        window?.makeFirstResponder(self)
        guard !s.isEmpty else { return }
        let attr = NSAttributedString(string: s, attributes: [
            .font: f.font!, .foregroundColor: f.textColor ?? color,
        ])
        add(.text(attr, origin: CGPoint(x: frame.minX + 2, y: frame.minY + 1)))
    }

    private func cancelText() {
        editor?.removeFromSuperview()
        editor = nil
        window?.makeFirstResponder(self)
    }

    // MARK: Tastatur (nur im Zeichenmodus)

    override func keyDown(with event: NSEvent) {
        let cmd = event.modifierFlags.contains(.command)
        let shift = event.modifierFlags.contains(.shift)
        let key = event.charactersIgnoringModifiers?.lowercased() ?? ""

        if cmd {
            if key == "z" { shift ? redo() : undo() } else { super.keyDown(with: event) }
            return
        }
        if key == "\u{1b}" { delegate?.canvasRequestsPointerMode(); return }  // Esc

        // Ausgewähltes Element: ⌫ löscht, Pfeiltasten schieben (mit ⇧ in 10er-Schritten)
        if tool == .select, let i = selected, marks.indices.contains(i) {
            let step: CGFloat = shift ? 10 : 1
            let arrows: [Int: (CGFloat, CGFloat)] = [
                NSLeftArrowFunctionKey: (-step, 0), NSRightArrowFunctionKey: (step, 0),
                NSUpArrowFunctionKey: (0, step), NSDownArrowFunctionKey: (0, -step),
            ]
            let code = Int(event.charactersIgnoringModifiers?.unicodeScalars.first?.value ?? 0)
            if code == 0x7f || code == NSDeleteFunctionKey {
                checkpoint()
                let removed = marks.remove(at: i)
                selected = nil
                setNeedsDisplay(selectionRect(removed))
                return
            }
            if let (dx, dy) = arrows[code] {
                checkpoint()
                moveSelected(dx: dx, dy: dy)
                return
            }
        }
        if let t = Tool.allCases.first(where: { $0.key == key }) { delegate?.canvasSelectTool(t); return }
        switch key {
        case "c": clear()
        case "+", "=", "]": delegate?.canvasSelectWidth(level: widthLevel + 1)
        case "-", "[": delegate?.canvasSelectWidth(level: widthLevel - 1)
        case "1", "2", "3", "4", "5", "6": delegate?.canvasSelectColor(index: Int(key)! - 1)
        default: super.keyDown(with: event)
        }
    }

    // MARK: Rückgängig

    private func checkpoint() {
        undoStack.append(marks)
        if undoStack.count > undoLimit { undoStack.removeFirst() }
        redoStack.removeAll()
    }

    private func add(_ m: Mark) {
        checkpoint()
        marks.append(m)
        setNeedsDisplay(m.bounds)
    }

    func undo() {
        commitText()
        guard let prev = undoStack.popLast() else { return }
        selected = nil
        redoStack.append(marks)
        marks = prev
        needsDisplay = true
    }

    func redo() {
        guard let next = redoStack.popLast() else { return }
        selected = nil
        undoStack.append(marks)
        marks = next
        needsDisplay = true
    }

    func clear() {
        commitText()
        guard !marks.isEmpty else { return }
        checkpoint()
        selected = nil
        marks.removeAll()
        needsDisplay = true
    }

    /// Nur für Messungen: viele zufällige Striche erzeugen.
    func addDemoStrokes(count: Int, pointsPerStroke: Int) {
        let colors: [NSColor] = [.systemRed, .systemBlue, .systemGreen, .black, .systemOrange]
        for i in 0..<count {
            let t: Tool = i % 4 == 0 ? .highlighter : .pen
            var f = Freehand(color: colors[i % colors.count].withAlphaComponent(t.alpha).cgColor, width: t.widths[1])
            var p = CGPoint(x: .random(in: 0...bounds.width), y: .random(in: 0...bounds.height))
            for _ in 0..<pointsPerStroke {
                p.x = min(max(p.x + .random(in: -12...12), 0), bounds.width)
                p.y = min(max(p.y + .random(in: -12...12), 0), bounds.height)
                f.append(p)
            }
            marks.append(f.mark)
        }
        needsDisplay = true
    }

    // MARK: Cursor

    override func resetCursorRects() {
        guard drawingEnabled else { return }
        addCursorRect(bounds, cursor: tool == .text ? .iBeam : .crosshair)
    }
}
