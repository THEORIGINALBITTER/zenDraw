import AppKit

// MARK: - Werkzeuge

enum Tool: CaseIterable {
    case select, pen, highlighter, line, arrow, rect, ellipse, text, eraser

    /// Vier Stufen je Werkzeug: Strichstärke in Punkt, bei Text die Schriftgröße,
    /// beim Radierer der Fangradius.
    var widths: [CGFloat] {
        switch self {
        case .highlighter: return [10, 20, 32, 48]
        case .text: return [18, 28, 40, 64]
        case .eraser: return [6, 12, 24, 40]
        default: return [2, 4, 8, 16]
        }
    }

    var alpha: CGFloat { self == .highlighter ? 0.35 : 1 }

    var isShape: Bool { [.line, .arrow, .rect, .ellipse].contains(self) }

    var symbol: String {
        switch self {
        case .select: return "arrow.up.and.down.and.arrow.left.and.right"
        case .pen: return "pencil"
        case .highlighter: return "highlighter"
        case .line: return "line.diagonal"
        case .arrow: return "arrow.up.right"
        case .rect: return "rectangle"
        case .ellipse: return "circle"
        case .text: return "textformat"
        case .eraser: return "eraser"
        }
    }

    var title: String {
        switch self {
        case .select: return "Auswählen und verschieben (V), ⌫ löscht, Pfeiltasten schieben"
        case .pen: return "Stift (P)"
        case .highlighter: return "Textmarker (M)"
        case .line: return "Linie (L), mit ⇧ gerade"
        case .arrow: return "Pfeil (A), mit ⇧ gerade"
        case .rect: return "Rechteck (R), mit ⇧ Quadrat"
        case .ellipse: return "Ellipse (O), mit ⇧ Kreis"
        case .text: return "Text (T)"
        case .eraser: return "Radierer (E): löscht ganze Striche"
        }
    }

    var key: String {
        switch self {
        case .select: return "v"
        case .pen: return "p"
        case .highlighter: return "m"
        case .line: return "l"
        case .arrow: return "a"
        case .rect: return "r"
        case .ellipse: return "o"
        case .text: return "t"
        case .eraser: return "e"
        }
    }
}

// MARK: - Fertige Elemente

/// Ein fertiges Element auf der Zeichenebene: ein Pfad (Strich oder Form) oder ein Text.
/// Alles bleibt Vektor; es werden keine Bitmaps gespeichert.
struct Mark {
    enum Content {
        case path(CGPath, width: CGFloat, color: CGColor)
        case text(NSAttributedString, origin: CGPoint)
    }

    let content: Content
    let bounds: CGRect

    static func path(_ p: CGPath, width: CGFloat, color: CGColor) -> Mark {
        Mark(content: .path(p, width: width, color: color),
             bounds: p.boundingBoxOfPath.insetBy(dx: -width, dy: -width))
    }

    static func text(_ s: NSAttributedString, origin: CGPoint) -> Mark {
        Mark(content: .text(s, origin: origin),
             bounds: CGRect(origin: origin, size: s.size()).insetBy(dx: -2, dy: -2))
    }

    func draw(in ctx: CGContext) {
        switch content {
        case let .path(p, width, color):
            ctx.setStrokeColor(color)
            ctx.setLineWidth(width)
            ctx.addPath(p)
            ctx.strokePath()
        case let .text(s, origin):
            s.draw(at: origin)
        }
    }

    /// Dasselbe Element, um dx/dy verschoben.
    func moved(dx: CGFloat, dy: CGFloat) -> Mark {
        let b = bounds.offsetBy(dx: dx, dy: dy)
        switch content {
        case let .path(p, width, color):
            var t = CGAffineTransform(translationX: dx, y: dy)
            let q = p.copy(using: &t) ?? p
            return Mark(content: .path(q, width: width, color: color), bounds: b)
        case let .text(s, origin):
            return Mark(content: .text(s, origin: CGPoint(x: origin.x + dx, y: origin.y + dy)), bounds: b)
        }
    }

    func hit(_ point: CGPoint, radius: CGFloat) -> Bool {
        guard bounds.insetBy(dx: -radius, dy: -radius).contains(point) else { return false }
        switch content {
        case let .path(p, width, _):
            let outline = p.copy(strokingWithWidth: width + radius * 2,
                                 lineCap: .round, lineJoin: .round, miterLimit: 10)
            return outline.contains(point)
        case .text:
            return true
        }
    }
}

// MARK: - Freihand-Strich im Entstehen

/// Wird beim Zeichnen schrittweise verlängert (geglättet über Mittelpunkte),
/// statt bei jedem Mauspunkt neu gebaut zu werden.
struct Freehand {
    let color: CGColor
    let width: CGFloat
    private(set) var points: [CGPoint] = []
    private let body = CGMutablePath()

    init(color: CGColor, width: CGFloat) {
        self.color = color
        self.width = width
    }

    mutating func append(_ p: CGPoint) {
        points.append(p)
        let n = points.count
        if n == 1 {
            body.move(to: p)
        } else if n >= 3 {
            let c = points[n - 2]
            body.addQuadCurve(to: CGPoint(x: (c.x + p.x) / 2, y: (c.y + p.y) / 2), control: c)
        }
    }

    /// Bereich, den der zuletzt hinzugefügte Punkt verändert hat.
    var lastSegmentRect: CGRect {
        var r = CGRect.null
        for p in points.suffix(3) { r = r.union(CGRect(origin: p, size: .zero)) }
        return r.insetBy(dx: -(width + 2), dy: -(width + 2))
    }

    var path: CGPath {
        let p = body.mutableCopy()!
        if let last = points.last { p.addLine(to: last) }
        return p
    }

    var mark: Mark { .path(path, width: width, color: color) }
}

// MARK: - Formen

enum Shapes {
    /// Pfad für Linie, Pfeil, Rechteck oder Ellipse zwischen zwei Punkten.
    /// Mit `constrain` (⇧): Linien auf 45°-Schritte, Rechteck/Ellipse quadratisch.
    static func path(_ tool: Tool, from a: CGPoint, to b0: CGPoint, width: CGFloat, constrain: Bool) -> CGPath {
        var b = b0
        let dx = b0.x - a.x, dy = b0.y - a.y
        if constrain {
            if tool == .line || tool == .arrow {
                let len = hypot(dx, dy)
                let angle = (atan2(dy, dx) / (.pi / 4)).rounded() * (.pi / 4)
                b = CGPoint(x: a.x + cos(angle) * len, y: a.y + sin(angle) * len)
            } else {
                let side = max(abs(dx), abs(dy))
                b = CGPoint(x: a.x + (dx < 0 ? -side : side), y: a.y + (dy < 0 ? -side : side))
            }
        }

        let p = CGMutablePath()
        switch tool {
        case .line:
            p.move(to: a); p.addLine(to: b)
        case .arrow:
            p.move(to: a); p.addLine(to: b)
            let len = hypot(b.x - a.x, b.y - a.y)
            if len > 1 {
                let head = min(max(12, width * 3.5), len * 0.6)
                let ang = atan2(b.y - a.y, b.x - a.x)
                let spread: CGFloat = .pi / 7
                p.move(to: CGPoint(x: b.x - head * cos(ang - spread), y: b.y - head * sin(ang - spread)))
                p.addLine(to: b)
                p.addLine(to: CGPoint(x: b.x - head * cos(ang + spread), y: b.y - head * sin(ang + spread)))
            }
        case .rect:
            p.addRect(CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y)))
        case .ellipse:
            p.addEllipse(in: CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y)))
        default:
            break
        }
        return p
    }
}
