// Draws the picture behind the icons in the installer window: swift mac/background.swift OUT.png SCALE
import AppKit
let scale = Double(CommandLine.arguments[2])!, w = 600.0, h = 380.0
let image = NSBitmapImageRep(
  bitmapDataPlanes: nil, pixelsWide: Int(w * scale), pixelsHigh: Int(h * scale), bitsPerSample: 8, samplesPerPixel: 4,
  hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
image.size = NSSize(width: w, height: h)
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
NSColor(srgbRed: 0.93, green: 0.95, blue: 0.98, alpha: 1).setFill()
NSRect(x: 0, y: 0, width: w, height: h).fill()
func text(_ string: String, _ size: Double, _ weight: NSFont.Weight, _ gray: Double, _ top: Double) {
  let line = NSAttributedString(string: string, attributes: [
    .font: NSFont.systemFont(ofSize: size, weight: weight), .foregroundColor: NSColor(white: gray, alpha: 1)])
  line.draw(at: NSPoint(x: (w - line.size().width) / 2, y: h - top - line.size().height))
}
text("Drag Manga Translator to Applications", 20, .semibold, 0.13, 36)
let arrow = NSBezierPath()
arrow.move(to: NSPoint(x: 262, y: 195)); arrow.line(to: NSPoint(x: 336, y: 195))
arrow.move(to: NSPoint(x: 316, y: 213)); arrow.line(to: NSPoint(x: 336, y: 195)); arrow.line(to: NSPoint(x: 316, y: 177))
arrow.lineWidth = 6; arrow.lineCapStyle = .round; arrow.lineJoinStyle = .round
NSColor(srgbRed: 0.12, green: 0.40, blue: 0.85, alpha: 1).setStroke()
arrow.stroke()
try! image.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
