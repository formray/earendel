// Synthetic fixtures for the media tests, made on the spot (never a person's files):
//   make_fixtures image <out.png> <text>            black text on white
//   make_fixtures scan <out.pdf> <text> <text2>     two pages that are pictures only (no text layer)
//   make_fixtures video <out.mov> <audio> <seconds> three plain colours in turn, with the audio as its track

import AVFoundation
import CoreGraphics
import CoreText
import Foundation
import ImageIO
import UniformTypeIdentifiers

func picture(_ text: String, width: Int, height: Int) -> CGImage {
    let ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let font = CTFontCreateWithName("Helvetica" as CFString, min(CGFloat(height) / 14, CGFloat(width) / 24), nil)
    var y = CGFloat(height) * 0.8
    for line in text.components(separatedBy: "|") {
        let attributed = NSAttributedString(string: line, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font,
                                                                        NSAttributedString.Key(kCTForegroundColorAttributeName as String): CGColor(red: 0, green: 0, blue: 0, alpha: 1)])
        ctx.textPosition = CGPoint(x: CGFloat(width) * 0.08, y: y)
        CTLineDraw(CTLineCreateWithAttributedString(attributed), ctx)
        y -= CGFloat(height) / 9
    }
    return ctx.makeImage()!
}

func solid(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) -> CVPixelBuffer {
    var buffer: CVPixelBuffer?
    CVPixelBufferCreate(nil, 320, 240, kCVPixelFormatType_32ARGB, nil, &buffer)
    CVPixelBufferLockBaseAddress(buffer!, [])
    let ctx = CGContext(data: CVPixelBufferGetBaseAddress(buffer!), width: 320, height: 240, bitsPerComponent: 8,
                        bytesPerRow: CVPixelBufferGetBytesPerRow(buffer!), space: CGColorSpaceCreateDeviceRGB(),
                        bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue)!
    ctx.setFillColor(CGColor(red: r, green: g, blue: b, alpha: 1))
    ctx.fill(CGRect(x: 0, y: 0, width: 320, height: 240))
    CVPixelBufferUnlockBaseAddress(buffer!, [])
    return buffer!
}

func video(_ out: String, _ audioPath: String, _ seconds: Double) async throws {
    let url = URL(fileURLWithPath: out)
    try? FileManager.default.removeItem(at: url)
    let writer = try AVAssetWriter(outputURL: url, fileType: .mov)
    let input = AVAssetWriterInput(mediaType: .video, outputSettings: [AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: 320, AVVideoHeightKey: 240])
    let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: nil)
    writer.add(input)
    let source = AVURLAsset(url: URL(fileURLWithPath: audioPath))
    let track = try await source.loadTracks(withMediaType: .audio).first!
    let reader = try AVAssetReader(asset: source)
    let pcm: [String: Any] = [AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 44100, AVNumberOfChannelsKey: 1,
                              AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false, AVLinearPCMIsNonInterleaved: false]
    let output = AVAssetReaderTrackOutput(track: track, outputSettings: pcm)
    reader.add(output)
    let audioInput = AVAssetWriterInput(mediaType: .audio, outputSettings: [AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 44100, AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 64000])
    writer.add(audioInput)
    writer.startWriting()
    writer.startSession(atSourceTime: .zero)
    reader.startReading()
    let colours: [(CGFloat, CGFloat, CGFloat)] = [(0.9, 0.1, 0.1), (0.1, 0.8, 0.2), (0.1, 0.2, 0.9)]
    let fps = 10, total = Int(seconds * Double(fps))
    var samples: [CMSampleBuffer] = []
    while let sample = output.copyNextSampleBuffer() { samples.append(sample) }
    // The writer interleaves its tracks: feed whichever input is ready, until both are done.
    var (frame, next) = (0, 0)
    while frame < total || next < samples.count {
        var fed = false
        if frame < total && input.isReadyForMoreMediaData {
            let c = colours[min(colours.count - 1, frame * colours.count / total)]
            adaptor.append(solid(c.0, c.1, c.2), withPresentationTime: CMTime(value: CMTimeValue(frame), timescale: CMTimeScale(fps)))
            frame += 1
            if frame == total { input.markAsFinished() }
            fed = true
        }
        if next < samples.count && audioInput.isReadyForMoreMediaData {
            audioInput.append(samples[next])
            next += 1
            if next == samples.count { audioInput.markAsFinished() }
            fed = true
        }
        if !fed { try await Task.sleep(nanoseconds: 1_000_000) }
    }
    if samples.isEmpty { audioInput.markAsFinished() }
    await writer.finishWriting()
    if writer.status != .completed { throw NSError(domain: "video", code: 1) }
}

@main
struct Main {
    static func main() async throws {
        let a = CommandLine.arguments
        switch a[1] {
        case "image":
            let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: a[2]) as CFURL, UTType.png.identifier as CFString, 1, nil)!
            CGImageDestinationAddImage(dest, picture(a[3], width: 1400, height: 600), nil)
            CGImageDestinationFinalize(dest)
        case "check-page-margin":
            // picture() puts the first letter 8% from the left. A PDF drawn at
            // native point size in the middle of a large canvas loses this mark.
            let bytes = try Data(contentsOf: URL(fileURLWithPath: a[2]))
            let source = CGImageSourceCreateWithData(bytes as CFData, nil)!
            let page = CGImageSourceCreateImageAtIndex(source, 0, nil)!
            let ctx = CGContext(data: nil, width: 200, height: 280, bitsPerComponent: 8, bytesPerRow: 200,
                                space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)!
            ctx.draw(page, in: CGRect(x: 0, y: 0, width: 200, height: 280))
            let pixels = ctx.data!.assumingMemoryBound(to: UInt8.self)
            let ink = (0..<280).contains { y in (10..<32).contains { x in pixels[y * 200 + x] < 160 } }
            if !ink { exit(3) }
        case "scan":
            var box = CGRect(x: 0, y: 0, width: 595, height: 842)
            let ctx = CGContext(URL(fileURLWithPath: a[2]) as CFURL, mediaBox: &box, nil)!
            for text in a[3...] {
                ctx.beginPDFPage(nil)
                ctx.draw(picture(text, width: 1240, height: 1754), in: box)
                ctx.endPDFPage()
            }
            ctx.closePDF()
        case "video":
            try await video(a[2], a[3], Double(a[4])!)
        default:
            exit(2)
        }
    }
}
