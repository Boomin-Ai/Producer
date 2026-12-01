"""LLDB probe for Chromium's AppKit KVO registrations in the isolated test build."""
import lldb


def objc_value(frame, expression):
    options = lldb.SBExpressionOptions()
    options.SetLanguage(lldb.eLanguageTypeObjC_plus_plus)
    options.SetIgnoreBreakpoints(True)
    options.SetTimeoutInMicroSeconds(700000)
    value = frame.EvaluateExpression(expression, options)
    return value.GetSummary() or value.GetValue() or '<unavailable>'


def registration(frame, location, _):
    thread = frame.GetThread()
    for index in range(1, min(5, thread.GetNumFrames())):
        module = thread.GetFrameAtIndex(index).GetModule().GetFileSpec().GetFilename() or ''
        if module == 'Chromium Embedded Framework':
            receiver = objc_value(frame, '(const char *)object_getClassName((id)$x0)')
            observer = objc_value(frame, '(const char *)object_getClassName((id)$x2)')
            key = objc_value(frame, '(const char *)[(NSString *)$x3 UTF8String]')
            print(f'CEF KVO receiver={receiver} observer={observer} key={key}', flush=True)
            break
    return False  # Continue until the native exception.


def watch(debugger):
    target = debugger.GetSelectedTarget()
    bp = target.BreakpointCreateByName('-[NSObject(NSKeyValueObserverRegistration) addObserver:forKeyPath:options:context:]')
    bp.SetScriptCallbackFunction(__name__ + '.registration')
    print('Tracing Chromium KVO registrations', flush=True)
