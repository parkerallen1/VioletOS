// swift tools/aac_symbols.swift SIDE OUT_DIR FILE.svg...: every SVG fitted into a SIDE x SIDE
// transparent picture, as raw RGBA (straight alpha). AppKit draws them, so nothing is installed.
import AppKit

let args = CommandLine.arguments
let side = Int(args[1])!
for path in args[3...] {
    guard let image = NSImage(contentsOfFile: path), image.size.width > 0 else {
        fatalError("not a picture: \(path)")
    }
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: side * 4, bitsPerPixel: 32)!
    NSGraphicsContext.saveGraphicsState()
    let context = NSGraphicsContext(bitmapImageRep: rep)!
    context.imageInterpolation = .high
    NSGraphicsContext.current = context
    let k = min(CGFloat(side) / image.size.width, CGFloat(side) / image.size.height)
    let (w, h) = (image.size.width * k, image.size.height * k)
    image.draw(in: NSRect(x: (CGFloat(side) - w) / 2, y: (CGFloat(side) - h) / 2, width: w, height: h))
    NSGraphicsContext.restoreGraphicsState()
    var bytes = Data(bytes: rep.bitmapData!, count: side * side * 4)
    // a bitmap context keeps its colours premultiplied: give them back
    for at in stride(from: 0, to: bytes.count, by: 4) where bytes[at + 3] > 0 && bytes[at + 3] < 255 {
        let alpha = Int(bytes[at + 3])
        for c in 0..<3 { bytes[at + c] = UInt8(min(255, (Int(bytes[at + c]) * 255 + alpha / 2) / alpha)) }
    }
    let name = URL(fileURLWithPath: path).deletingPathExtension().lastPathComponent
    try! bytes.write(to: URL(fileURLWithPath: args[2] + "/" + name + ".rgba"))
}
