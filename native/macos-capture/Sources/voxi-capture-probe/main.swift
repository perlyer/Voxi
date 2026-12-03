import Foundation
import VoxiCaptureProbe

private struct Options {
    var seconds = 15.0
    var outputPath = "/tmp/voxi-macos-probe.json"
    var microphoneID: String?

    static func parse(_ arguments: [String]) throws -> Options {
        var options = Options()
        var index = 1
        while index < arguments.count {
            let option = arguments[index]
            switch option {
            case "--seconds":
                index += 1
                guard index < arguments.count, let seconds = Double(arguments[index]), seconds > 0 else {
                    throw ArgumentError.invalidValue(option)
                }
                options.seconds = seconds
            case "--output":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else {
                    throw ArgumentError.invalidValue(option)
                }
                options.outputPath = arguments[index]
            case "--microphone-id":
                index += 1
                guard index < arguments.count, !arguments[index].isEmpty else {
                    throw ArgumentError.invalidValue(option)
                }
                options.microphoneID = arguments[index]
            default:
                throw ArgumentError.unknownOption(option)
            }
            index += 1
        }
        return options
    }
}

private enum ArgumentError: LocalizedError {
    case invalidValue(String)
    case unknownOption(String)

    var errorDescription: String? {
        switch self {
        case let .invalidValue(option):
            return "missing or invalid value for \(option)"
        case let .unknownOption(option):
            return "unknown option: \(option)"
        }
    }
}

private func write(_ report: CaptureReport, to path: String) throws {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
    var data = try encoder.encode(report)
    data.append(0x0A)
    try data.write(to: URL(fileURLWithPath: path), options: .atomic)
}

Task {
    do {
        let options = try Options.parse(CommandLine.arguments)
        let report = await CaptureProbe(requestedMicrophoneID: options.microphoneID)
            .run(seconds: options.seconds)
        try write(report, to: options.outputPath)
        FileHandle.standardOutput.write(Data("wrote \(options.outputPath)\n".utf8))
        exit(report.errors.isEmpty ? EXIT_SUCCESS : EXIT_FAILURE)
    } catch {
        FileHandle.standardError.write(Data("voxi-capture-probe: \(error)\n".utf8))
        exit(EXIT_FAILURE)
    }
}

dispatchMain()
