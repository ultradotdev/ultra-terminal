import AppKit

// Finder measures the icon centers from the top left of its content area.
let width = 640, height = 380
let folder = URL(fileURLWithPath: CommandLine.arguments[1])
func color(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16) / 255, green: CGFloat((hex >> 8) & 255) / 255,
            blue: CGFloat(hex & 255) / 255, alpha: 1)
}

for scale in [1, 2] {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width * scale,
        pixelsHigh: height * scale, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
        isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let graphics = NSGraphicsContext(bitmapImageRep: bitmap)!
    NSGraphicsContext.current = graphics
    let ctx = graphics.cgContext
    ctx.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
    NSGradient(colors: [color(0xd4f6ef), color(0xf8fbff), color(0xe9e7ff)])!
        .draw(in: CGRect(x: 0, y: 0, width: width, height: height), angle: 32)

    // Fine contour lines frame the two live Finder icons.
    for i in 0..<20 {
        let offset = CGFloat(i) * 9
        ctx.setLineWidth(0.85)
        ctx.setStrokeColor(color(0x008f83).withAlphaComponent(0.13).cgColor)
        ctx.move(to: CGPoint(x: -10, y: 196 - offset))
        ctx.addCurve(to: CGPoint(x: 360, y: -12 - offset),
                     control1: CGPoint(x: 68, y: 10 - offset),
                     control2: CGPoint(x: 147, y: 127 - offset))
        ctx.strokePath()
        ctx.setStrokeColor(color(0x8271df).withAlphaComponent(0.14).cgColor)
        ctx.move(to: CGPoint(x: 402 + offset, y: 390))
        ctx.addCurve(to: CGPoint(x: 650 + offset, y: 168),
                     control1: CGPoint(x: 475 + offset, y: 284),
                     control2: CGPoint(x: 591 + offset, y: 350))
        ctx.strokePath()
    }

    func label(_ text: String, at top: CGFloat, size: CGFloat, weight: NSFont.Weight, ink: Int) {
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: size, weight: weight), .foregroundColor: color(ink)
        ]
        let bounds = text.size(withAttributes: attributes)
        text.draw(at: NSPoint(x: (640 - bounds.width) / 2, y: 380 - top - bounds.height),
                  withAttributes: attributes)
    }
    label("Install Ultra Terminal", at: 43, size: 30, weight: .bold, ink: 0x171c33)
    label("Drag Ultra Terminal to Applications", at: 89, size: 16, weight: .regular, ink: 0x454d65)

    ctx.setStrokeColor(color(0x009580).cgColor)
    ctx.setLineWidth(5)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)
    ctx.move(to: CGPoint(x: 275, y: 163))
    ctx.addLine(to: CGPoint(x: 365, y: 163))
    ctx.move(to: CGPoint(x: 348, y: 180))
    ctx.addLine(to: CGPoint(x: 365, y: 163))
    ctx.addLine(to: CGPoint(x: 348, y: 146))
    ctx.strokePath()
    NSGraphicsContext.current = nil
    let name = scale == 1 ? "install.png" : "install@2x.png"
    try bitmap.representation(using: .png, properties: [:])!.write(to: folder.appendingPathComponent(name))
}
