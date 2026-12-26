// earendel-media: what macOS itself can read out of a media file, for Arc (docs/design/file-readers.md).
//
//   earendel-media probe <file>                     {"duration", "audio", "video", "width", "height"}
//   earendel-media audio <file> <out.wav> <max_s>   16 kHz mono 16-bit WAV of the first audio track
//   earendel-media frames <file> <dir> <max>        keyframes at scene changes, JPEG, {"frames": [{"t", "path"}]}
//   earendel-media ocr <image>                      {"pages": [{"page": 1, "text"}]}
//   earendel-media pdf-page <pdf> <page>           render one 1-based page as a bounded PNG
//   earendel-media ocr-pdf <pdf> <pages>            pages "1,4,5" (1-based) rendered and read
//
// AVFoundation, Vision and PDFKit only: nothing to download, nothing leaves the Mac. One JSON object
// on stdout; on failure {"error": reason} and exit 1. The host runs it with a time limit.

import AVFoundation
import CoreGraphics
import Foundation
import ImageIO
import PDFKit
import UniformTypeIdentifiers
import Vision

struct Failure: Error {
    let reason: String
}

func emit(_ value: Any) {
    let data = (try? JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])) ?? Data("{}".utf8)
    FileHandle.standardOutput.write(data)
    FileHandle.standardOutput.write(Data("\n".utf8))
}

func asset(_ path: String) -> AVURLAsset {
    AVURLAsset(url: URL(fileURLWithPath: path), options: [AVURLAssetPreferPreciseDurationAndTimingKey: true])
}

func probe(_ path: String) async throws -> [String: Any] {
    let a = asset(path)
    let duration = try await a.load(.duration).seconds
    let audio = try await a.loadTracks(withMediaType: .audio)
    let video = try await a.loadTracks(withMediaType: .video)
    var out: [String: Any] = ["duration": duration.isFinite ? duration : 0, "audio": !audio.isEmpty, "video": !video.isEmpty]
    if let track = video.first {
        let size = try await track.load(.naturalSize).applying(try await track.load(.preferredTransform))
        out["width"] = Int(abs(size.width))
        out["height"] = Int(abs(size.height))
    }
    return out
}

/// The first audio track as 16 kHz mono 16-bit PCM, streamed into a WAV file; at most `maxSeconds`.
func audio(_ path: String, _ output: String, _ maxSeconds: Double) async throws -> [String: Any] {
    let a = asset(path)
    guard let track = try await a.loadTracks(withMediaType: .audio).first else { throw Failure(reason: "no_audio") }
    let reader = try AVAssetReader(asset: a)
    if maxSeconds > 0 {
        reader.timeRange = CMTimeRange(start: .zero, duration: CMTime(seconds: maxSeconds, preferredTimescale: 600))
    }
    let settings: [String: Any] = [
        AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: 16000, AVNumberOfChannelsKey: 1,
        AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
        AVLinearPCMIsNonInterleaved: false,
    ]
    let trackOutput = AVAssetReaderTrackOutput(track: track, outputSettings: settings)
    trackOutput.alwaysCopiesSampleData = false
    guard reader.canAdd(trackOutput) else { throw Failure(reason: "unreadable") }
    reader.add(trackOutput)
    guard FileManager.default.createFile(atPath: output, contents: nil), let file = FileHandle(forWritingAtPath: output) else {
        throw Failure(reason: "cannot_write")
    }
    defer { try? file.close() }
    file.write(Data(count: 44))
    guard reader.startReading() else { throw Failure(reason: "unreadable") }
    var bytes = 0
    while let buffer = trackOutput.copyNextSampleBuffer() {
        guard let block = CMSampleBufferGetDataBuffer(buffer) else { continue }
        let length = CMBlockBufferGetDataLength(block)
        var data = Data(count: length)
        let status = data.withUnsafeMutableBytes { raw in
            CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: length, destination: raw.baseAddress!)
        }
        if status == kCMBlockBufferNoErr {
            file.write(data)
            bytes += length
        }
    }
    if reader.status == .failed { throw Failure(reason: "unreadable") }
    try file.seek(toOffset: 0)
    file.write(wavHeader(dataBytes: bytes))
    return ["duration": Double(bytes) / 32000.0, "bytes": bytes + 44]
}

func wavHeader(dataBytes: Int) -> Data {
    var h = Data()
    func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { h.append(contentsOf: $0) } }
    func u16(_ v: UInt16) { withUnsafeBytes(of: v.littleEndian) { h.append(contentsOf: $0) } }
    h.append(contentsOf: Array("RIFF".utf8)); u32(UInt32(36 + dataBytes)); h.append(contentsOf: Array("WAVE".utf8))
    h.append(contentsOf: Array("fmt ".utf8)); u32(16); u16(1); u16(1); u32(16000); u32(32000); u16(2); u16(16)
    h.append(contentsOf: Array("data".utf8)); u32(UInt32(dataBytes))
    return h
}

/// A 32x32 grey copy, to compare frames cheaply.
func thumb(_ image: CGImage) -> [UInt8] {
    var pixels = [UInt8](repeating: 0, count: 32 * 32)
    pixels.withUnsafeMutableBytes { raw in
        if let ctx = CGContext(data: raw.baseAddress, width: 32, height: 32, bitsPerComponent: 8, bytesPerRow: 32,
                               space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue) {
            ctx.interpolationQuality = .low
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: 32, height: 32))
        }
    }
    return pixels
}

func change(_ a: [UInt8], _ b: [UInt8]) -> Double {
    zip(a, b).reduce(0.0) { $0 + Double(abs(Int($1.0) - Int($1.1))) } / Double(a.count * 255)
}

func writeJPEG(_ image: CGImage, _ path: String) throws {
    guard let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL, UTType.jpeg.identifier as CFString, 1, nil) else {
        throw Failure(reason: "cannot_write")
    }
    CGImageDestinationAddImage(dest, image, [kCGImageDestinationLossyCompressionQuality: 0.8] as CFDictionary)
    guard CGImageDestinationFinalize(dest) else { throw Failure(reason: "cannot_write") }
}

/// Keyframes: candidates spread over the video, the first one and those after the largest visual
/// changes kept (never two closer than a fraction of the length, never one that barely changed), at
/// most `max`, in time order.
func frames(_ path: String, _ dir: String, _ max: Int) async throws -> [String: Any] {
    let a = asset(path)
    guard try await !a.loadTracks(withMediaType: .video).isEmpty else { throw Failure(reason: "no_video") }
    let duration = try await a.load(.duration).seconds
    guard duration.isFinite, duration > 0, max > 0 else { throw Failure(reason: "unreadable") }
    let generator = AVAssetImageGenerator(asset: a)
    generator.appliesPreferredTrackTransform = true
    generator.maximumSize = CGSize(width: 1024, height: 1024)
    let tolerance = CMTime(seconds: min(1.0, duration / 100), preferredTimescale: 600)
    generator.requestedTimeToleranceBefore = tolerance
    generator.requestedTimeToleranceAfter = tolerance
    let count = Swift.max(1, Swift.min(max * 6, Int(duration.rounded(.up))))
    var candidates: [(t: Double, image: CGImage, change: Double)] = []
    var previous: [UInt8]? = nil
    for i in 0..<count {
        let t = duration * (Double(i) + 0.5) / Double(count)
        guard let (image, _) = try? await generator.image(at: CMTime(seconds: t, preferredTimescale: 600)) else { continue }
        let small = thumb(image)
        candidates.append((t, image, previous.map { change($0, small) } ?? 1.0))
        previous = small
    }
    guard !candidates.isEmpty else { throw Failure(reason: "unreadable") }
    let gap = duration / Double(max * 2)
    var chosen: [Int] = []
    for index in candidates.indices.sorted(by: { candidates[$0].change > candidates[$1].change }) {
        if chosen.count >= max { break }
        // A frame that looks like the one before it adds nothing (a still talk, a slide kept).
        if candidates[index].change < 0.02 { break }
        if chosen.allSatisfy({ abs(candidates[$0].t - candidates[index].t) >= gap }) { chosen.append(index) }
    }
    try FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    var out: [[String: Any]] = []
    for index in chosen.sorted() {
        let file = (dir as NSString).appendingPathComponent(String(format: "frame-%03d.jpg", out.count + 1))
        try writeJPEG(candidates[index].image, file)
        out.append(["t": (candidates[index].t * 10).rounded() / 10, "path": file, "change": (candidates[index].change * 1000).rounded() / 1000])
    }
    return ["duration": duration, "frames": out]
}

/// The text Vision reads in an image, line by line from the top (Italian and English).
func recognise(_ image: CGImage, level: VNRequestTextRecognitionLevel) throws -> String {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = level
    request.recognitionLanguages = ["it-IT", "en-US"]
    request.usesLanguageCorrection = true
    try VNImageRequestHandler(cgImage: image, options: [:]).perform([request])
    let lines = (request.results ?? []).compactMap { o -> (CGRect, String)? in
        guard let best = o.topCandidates(1).first else { return nil }
        return (o.boundingBox, best.string)
    }
    // Vision's origin is bottom-left: higher boxes first; on one line, left to right.
    let sorted = lines.sorted { l, r in
        abs(l.0.midY - r.0.midY) < Swift.min(l.0.height, r.0.height) / 2 ? l.0.minX < r.0.minX : l.0.midY > r.0.midY
    }
    var text = ""
    var lastY: CGFloat? = nil
    for (box, line) in sorted {
        if let y = lastY, abs(y - box.midY) < box.height / 2 { text += " " + line } else { text += (text.isEmpty ? "" : "\n") + line }
        lastY = box.midY
    }
    return text
}

func ocrImage(_ path: String, level: VNRequestTextRecognitionLevel) throws -> [String: Any] {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else { throw Failure(reason: "unreadable") }
    return ["pages": [["page": 1, "text": try recognise(image, level: level)]]]
}

/// Each listed page drawn at about 200 dpi (its long side at most 2,800 pixels) and read.
func ocrPDF(_ path: String, _ list: String, level: VNRequestTextRecognitionLevel) throws -> [String: Any] {
    guard let document = PDFDocument(url: URL(fileURLWithPath: path)) else { throw Failure(reason: "unreadable") }
    if document.isLocked && !document.unlock(withPassword: "") { throw Failure(reason: "encrypted") }
    let numbers = list.split(separator: ",").compactMap { Int($0.trimmingCharacters(in: .whitespaces)) }
    var pages: [[String: Any]] = []
    for number in numbers where number >= 1 && number <= document.pageCount {
        guard let page = document.page(at: number - 1) else { continue }
        let box = page.bounds(for: .mediaBox)
        let scale = Swift.min(200.0 / 72.0, 2800.0 / Swift.max(box.width, box.height, 1))
        let width = Int(box.width * scale), height = Int(box.height * scale)
        guard width > 0, height > 0, let ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                                         space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { continue }
        ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))
        ctx.scaleBy(x: scale, y: scale)
        ctx.translateBy(x: -box.minX, y: -box.minY)
        page.draw(with: .mediaBox, to: ctx)
        guard let image = ctx.makeImage() else { continue }
        pages.append(["page": number, "text": try recognise(image, level: level)])
    }
    return ["pages": pages, "count": document.pageCount]
}

/// A web view may finish loading an iframe without ever painting its PDF.
/// Render just the requested page with the system reader in this child process.
func pdfPage(_ path: String, _ number: Int) throws -> [String: Any] {
    guard number > 0, let document = PDFDocument(url: URL(fileURLWithPath: path)),
          !document.isLocked, number <= document.pageCount,
          let page = document.page(at: number - 1), let ref = page.pageRef else { throw Failure(reason: "unreadable") }
    let box = ref.getBoxRect(.cropBox)
    guard box.width.isFinite, box.height.isFinite, box.width > 0, box.height > 0 else { throw Failure(reason: "unreadable") }
    let rotated = ref.rotationAngle % 180 != 0
    let longest = max(box.width, box.height)
    let w = max(1, Int((rotated ? box.height : box.width) / longest * 1800))
    let h = max(1, Int((rotated ? box.width : box.height) / longest * 1800))
    guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                              space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { throw Failure(reason: "unreadable") }
    let bounds = CGRect(x: 0, y: 0, width: w, height: h)
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    ctx.fill(bounds)
    // getDrawingTransform can shrink a page but won't enlarge a small
    // point-space page to fill this Retina bitmap. Scale the context first.
    let points = CGRect(x: 0, y: 0, width: rotated ? box.height : box.width, height: rotated ? box.width : box.height)
    ctx.scaleBy(x: CGFloat(w) / points.width, y: CGFloat(h) / points.height)
    ctx.concatenate(ref.getDrawingTransform(.cropBox, rect: points, rotate: 0, preserveAspectRatio: true))
    ctx.drawPDFPage(ref)
    let bytes = NSMutableData()
    guard let image = ctx.makeImage(),
          let dst = CGImageDestinationCreateWithData(bytes, UTType.png.identifier as CFString, 1, nil)
    else { throw Failure(reason: "unreadable") }
    CGImageDestinationAddImage(dst, image, nil)
    guard CGImageDestinationFinalize(dst) else { throw Failure(reason: "unreadable") }
    return ["ok": true, "page": number, "pages": document.pageCount, "png": bytes.base64EncodedString(options: [])]
}

@main
struct Main {
    static func main() async {
        let args = CommandLine.arguments
        let command = args.count > 1 ? args[1] : ""
        func arg(_ i: Int) -> String { args.count > i ? args[i] : "" }
        do {
            let result: [String: Any]
            switch command {
            case "probe": result = try await probe(arg(2))
            case "audio": result = try await audio(arg(2), arg(3), Double(arg(4)) ?? 0)
            case "frames": result = try await frames(arg(2), arg(3), Int(arg(4)) ?? 8)
            case "ocr": result = try ocrImage(arg(2), level: arg(3) == "fast" ? .fast : .accurate)
            case "pdf-page": result = try pdfPage(arg(2), Int(arg(3)) ?? 0)
            case "ocr-pdf": result = try ocrPDF(arg(2), arg(3), level: arg(4) == "fast" ? .fast : .accurate)
            default: throw Failure(reason: "unknown_command")
            }
            emit(result)
        } catch let failure as Failure {
            emit(["error": failure.reason])
            exit(1)
        } catch {
            emit(["error": "unreadable", "detail": String(describing: error)])
            exit(1)
        }
    }
}
