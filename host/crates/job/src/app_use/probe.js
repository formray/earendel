// Disposable AppKit fixture for the ignored macOS test. No Apple Events, activation,
// network, clipboard, screen capture or access to another process. Run via osascript -l JavaScript.
ObjC.import("Cocoa");
ObjC.import("stdlib");

function run(argv) {
    const app = $.NSApplication.sharedApplication;
    app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);
    const win = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(
        $.NSMakeRect(32, 60, 300, 128), $.NSWindowStyleMaskTitled, $.NSBackingStoreBuffered, false
    );
    win.title = "Earendel isolated probe";
    const status = $.NSTextField.labelWithString("Ready");
    status.frame = $.NSMakeRect(24, 82, 240, 26);
    win.contentView.addSubview(status);
    let pressed = 0;
    const selfTest = argv[0] === "self-test";
    const model = argv[0] === "model-window";
    let replacement;
    function makeReplacement() {
        win.releasedWhenClosed = false;
        replacement = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(
            $.NSMakeRect(32, 60, 300, 128), $.NSWindowStyleMaskTitled, $.NSBackingStoreBuffered, false
        );
        replacement.title = "Earendel replacement probe";
        const arrived = $.NSTextField.labelWithString("Second window ready");
        arrived.frame = $.NSMakeRect(24, 82, 240, 26);
        replacement.contentView.addSubview(arrived);
    }
    if (argv[0] === "replace-window") makeReplacement();
    ObjC.registerSubclass({
        name: "EarendelFixtureController",
        methods: {
            "advance:": { types: ["void", ["id"]], implementation: function (sender) {
                pressed++;
                status.stringValue = "Preparing";
                sender.removeFromSuperview;
                console.log("advance " + pressed);
                if (model || argv[0] === "new-window") makeReplacement();
                if (replacement) {
                    win.close;
                    replacement.orderFrontRegardless;
                    console.log("replaced");
                    return;
                }
                $.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(1.9, this, "reveal:", null, false);
            }},
            "reveal:": { types: ["void", ["id"]], implementation: function () {
                status.stringValue = "Prepared";
                win.contentView.addSubview(confirm);
                console.log("revealed");
                if (selfTest) confirm.performClick(null);
            }},
            "confirm:": { types: ["void", ["id"]], implementation: function () {
                status.stringValue = pressed === 1 ? "Complete" : "Unexpected count";
                console.log(ObjC.unwrap(status.stringValue));
                if (selfTest) $.exit(pressed === 1 ? 0 : 1);
            }},
            "exercise:": { types: ["void", ["id"]], implementation: function () {
                advance.performClick(null);
            }},
            "end:": { types: ["void", ["id"]], implementation: function () {
                console.log("timeout");
                $.exit(2);
            }}
        }
    });
    const controller = $.EarendelFixtureController.alloc.init;
    function button(title, selector) {
        const control = $.NSButton.buttonWithTitleTargetAction(title, controller, selector);
        control.frame = $.NSMakeRect(20, 20, 160, 38);
        return control;
    }
    const advance = button("Advance", "advance:");
    const confirm = button("Confirm", "confirm:");
    win.contentView.addSubview(advance);
    win.orderFrontRegardless;
    if (selfTest) $.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(0.35, controller, "exercise:", null, false);
    $.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(model ? Number(argv[1]) : 30, controller, "end:", null, false);
    app.run;
}
