import AppKit
import Darwin
import Foundation

// Keep winit's monitor indices. NSScreen has a different ordering on some Macs.
func availableDisplays(_ list: String) -> [(String, String)] {
    list.split(separator: "\n").compactMap { row in
        let fields = row.split(whereSeparator: { $0.isWhitespace })
        guard row.contains("3840×2160"), let first = fields.first, Int(first) != nil else {
            return nil
        }
        return (String(first), String(row))
    }
}

let renderer = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/cubes")
if CommandLine.arguments.contains("--self-test") {
    let sample = "0  Main  1920×1080  60.00 Hz\n2  SR Display MN  3840×2160  60.00 Hz\n"
    precondition(availableDisplays(sample).map { $0.0 } == ["2"])
    precondition(FileManager.default.isExecutableFile(atPath: renderer.path))
    print("Display picker and bundled renderer OK")
    exit(0)
}
let app = NSApplication.shared
app.setActivationPolicy(.regular)
app.activate(ignoringOtherApps: true)
func fail(_ description: String) -> Never {
    let alert = NSAlert()
    alert.messageText = "ELF-MN1 Cubes"
    alert.informativeText = description
    alert.runModal()
    exit(1)
}
let probe = Process()
let result = Pipe()
probe.executableURL = renderer
probe.arguments = ["--list"]
probe.standardOutput = result
do { try probe.run() } catch { fail(error.localizedDescription) }
let data = result.fileHandleForReading.readDataToEndOfFile()
probe.waitUntilExit()
let displays = availableDisplays(String(decoding: data, as: UTF8.self))
guard probe.terminationStatus == 0, !displays.isEmpty else {
    fail("Extend the Sony display at 3840 × 2160 and 60 Hz, then launch again.")
}

let picker = NSPopUpButton()
picker.addItem(withTitle: "Select the Sony display")
for (_, name) in displays { picker.addItem(withTitle: name) }
let depth = NSSlider(value: 0.8, minValue: 0, maxValue: 1, target: nil, action: nil)
let ipd = NSTextField()
ipd.placeholderString = "Automatic"
let camera = NSButton(checkboxWithTitle: "Live head tracking", target: nil, action: nil)
camera.state = .on
let form = NSGridView(views: [
    [NSTextField(labelWithString: "Output"), picker],
    [NSTextField(labelWithString: "Depth"), depth],
    [NSTextField(labelWithString: "IPD (mm)"), ipd],
    [NSGridCell.emptyContentView, camera]
])
form.rowSpacing = 10
form.columnSpacing = 12
form.column(at: 0).xPlacement = .trailing
form.column(at: 1).width = 305
form.frame.size = form.fittingSize
let prompt = NSAlert()
prompt.messageText = "ELF-MN1   /   Tracked cubes"
prompt.informativeText = "Select the extended display. Live tracking turns on the camera. Leave IPD blank to use tracked eye separation. The demo closes after 90 seconds."
prompt.accessoryView = form
prompt.addButton(withTitle: "Start demo")
prompt.addButton(withTitle: "Cancel")
while prompt.runModal() == .alertFirstButtonReturn {
    let index = picker.indexOfSelectedItem - 1
    guard displays.indices.contains(index) else {
        prompt.informativeText = "Choose the Sony display from the list."
        continue
    }
    var args = [renderer.path, "--screen", displays[index].0, "--seconds", "90", "--depth", String(depth.doubleValue)]
    if camera.state == .off { args.append("--static") }
    let field = ipd.stringValue.trimmingCharacters(in: .whitespaces)
    if !field.isEmpty {
        guard let value = Double(field), (25...100).contains(value) else {
            prompt.informativeText = "Enter a total IPD of 25 to 100 mm or leave it blank."
            continue
        }
        args += ["--ipd-mm", String(value)]
    }
    // Replace the picker so quitting the renderer cannot reopen the launcher.
    let argv = args.map { strdup($0) } + [nil]
    _ = execv(renderer.path, argv)
    fail(String(cString: strerror(errno)))
}
