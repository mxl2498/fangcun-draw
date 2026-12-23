// Quick Look thumbnails of .tdraw and .cdr drawings in Finder (#5501).
// The first page is drawn by tracedraw-thumbnailer, linked in as a
// static library (tracedraw_ql.h); this file only hands Quick Look the
// picture. Built by packaging/macos/build-dmg.sh.
import CoreGraphics
import Foundation
import QuickLookThumbnailing

class ThumbnailProvider: QLThumbnailProvider {
    override func provideThumbnail(
        for request: QLFileThumbnailRequest,
        _ handler: @escaping (QLThumbnailReply?, Error?) -> Void
    ) {
        guard let data = try? Data(contentsOf: request.fileURL, options: .mappedIfSafe) else {
            handler(nil, nil)
            return
        }
        let scale = max(request.scale, 1)
        let longest = max(request.maximumSize.width, request.maximumSize.height) * scale
        let side = UInt32(min(max(longest, 16), 2048))
        var width: UInt32 = 0
        var height: UInt32 = 0
        let pixels = data.withUnsafeBytes { (raw: UnsafeRawBufferPointer) -> UnsafeMutablePointer<UInt8>? in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return nil }
            return tracedraw_ql_thumbnail(base, raw.count, side, &width, &height)
        }
        guard let px = pixels, width > 0, height > 0 else {
            handler(nil, nil)
            return
        }
        let count = Int(width) * Int(height) * 4
        let copied = CFDataCreate(nil, px, count)
        tracedraw_ql_free(px, width, height)
        guard
            let bytes = copied,
            let provider = CGDataProvider(data: bytes),
            let image = CGImage(
                width: Int(width),
                height: Int(height),
                bitsPerComponent: 8,
                bitsPerPixel: 32,
                bytesPerRow: Int(width) * 4,
                space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
                provider: provider,
                decode: nil,
                shouldInterpolate: true,
                intent: .defaultIntent
            )
        else {
            handler(nil, nil)
            return
        }
        let size = CGSize(width: CGFloat(width) / scale, height: CGFloat(height) / scale)
        let reply = QLThumbnailReply(contextSize: size, drawing: { context -> Bool in
            context.interpolationQuality = .high
            context.draw(image, in: CGRect(origin: .zero, size: size))
            return true
        })
        handler(reply, nil)
    }
}
