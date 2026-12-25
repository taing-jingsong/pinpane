// Draws assets/Pinpane.icns: a window with a pin, on Pinpane's blue. Run: scripts/make-icon.sh
import AppKit

func draw(_ px: Int) -> Data {
    let s = CGFloat(px)
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8,
                               samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                               colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)

    // macOS icon grid: the tile is 824/1024 of the canvas, corner radius 185/1024.
    let tile = NSRect(x: s * 100 / 1024, y: s * 100 / 1024, width: s * 824 / 1024, height: s * 824 / 1024)
    let bg = NSBezierPath(roundedRect: tile, xRadius: s * 185 / 1024, yRadius: s * 185 / 1024)
    NSGradient(starting: NSColor(srgbRed: 0.25, green: 0.56, blue: 1.0, alpha: 1),
               ending: NSColor(srgbRed: 0.06, green: 0.30, blue: 0.85, alpha: 1))!.draw(in: bg, angle: -90)

    // The floating window: white card with a title bar.
    let win = NSRect(x: tile.minX + tile.width * 0.13, y: tile.minY + tile.height * 0.14,
                     width: tile.width * 0.66, height: tile.height * 0.50)
    let r = s * 0.035
    NSColor(white: 0, alpha: 0.25).setFill()
    NSBezierPath(roundedRect: win.offsetBy(dx: 0, dy: -s * 0.012), xRadius: r, yRadius: r).fill()
    NSColor.white.setFill()
    NSBezierPath(roundedRect: win, xRadius: r, yRadius: r).fill()
    let bar = NSRect(x: win.minX, y: win.maxY - s * 0.075, width: win.width, height: s * 0.075)
    NSColor(srgbRed: 0.85, green: 0.89, blue: 0.96, alpha: 1).setFill()
    let barPath = NSBezierPath(roundedRect: bar, xRadius: r, yRadius: r)
    barPath.append(NSBezierPath(rect: NSRect(x: bar.minX, y: bar.minY, width: bar.width, height: bar.height / 2)))
    barPath.fill()
    for (i, c) in [NSColor.systemRed, .systemYellow, .systemGreen].enumerated() {
        c.setFill()
        let d = s * 0.026
        NSBezierPath(ovalIn: NSRect(x: bar.minX + s * 0.03 + CGFloat(i) * d * 1.6, y: bar.midY - d / 2,
                                    width: d, height: d)).fill()
    }

    // The pin, top right, over the window's corner.
    let config = NSImage.SymbolConfiguration(pointSize: s * 0.21, weight: .bold)
    if let pin = NSImage(systemSymbolName: "pin.fill", accessibilityDescription: nil)?
        .withSymbolConfiguration(config) {
        let tinted = NSImage(size: pin.size, flipped: false) { rect in
            pin.draw(in: rect)
            NSColor.white.set()
            rect.fill(using: .sourceAtop)
            return true
        }
        // Tilted, its point stuck in the window's top-right corner.
        let size = tinted.size
        let cg = NSGraphicsContext.current!.cgContext
        cg.saveGState()
        cg.setShadow(offset: CGSize(width: 0, height: -s * 0.01), blur: s * 0.03,
                     color: NSColor(white: 0, alpha: 0.35).cgColor)
        cg.translateBy(x: win.maxX - s * 0.07, y: win.maxY - s * 0.045)
        cg.rotate(by: -.pi / 6)
        tinted.draw(at: NSPoint(x: -size.width / 2, y: 0), from: .zero, operation: .sourceOver, fraction: 1)
        cg.restoreGState()
    }
    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])!
}

let dir = CommandLine.arguments[1]
for size in [16, 32, 128, 256, 512] {
    try! draw(size).write(to: URL(fileURLWithPath: "\(dir)/icon_\(size)x\(size).png"))
    try! draw(size * 2).write(to: URL(fileURLWithPath: "\(dir)/icon_\(size)x\(size)@2x.png"))
}
