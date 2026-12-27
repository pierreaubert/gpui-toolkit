// From the toolkit root in an x64 Visual Studio developer console:
// cargo rustc -p gpui-win-foreign --lib --crate-type cdylib
// cl /nologo /EHsc /std:c++17 crates\gpui-win-foreign\tests\native_host.cpp /Fe:target\debug\native_host.exe
// target\debug\native_host.exe
// Run in an interactive desktop session so DirectX can present the child HWND.
#ifdef _MSC_VER
#pragma comment(lib, "user32.lib")
#pragma comment(linker, "/manifestdependency:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\"")
#endif

#define NOMINMAX
#include <windows.h>
#include <cstdint>
#include <cstdio>
#include <cstdlib>

template <class Fn>
Fn symbol(HMODULE module, const char *name) {
    const auto proc = GetProcAddress(module, name);
    if (!proc) {
        std::fprintf(stderr, "Missing export %s (Win32 error %lu)\n", name, GetLastError());
        std::exit(2);
    }
    return reinterpret_cast<Fn>(proc);
}

void require(bool value, const char *message) {
    std::printf("%s %s\n", value ? "PASS" : "FAIL", message);
    std::fflush(stdout);
    if (!value) std::exit(1);
}

void check_size(HWND child, int width, int height, const char *label) {
    RECT bounds{};
    require(GetClientRect(child, &bounds) != 0, "read native child bounds");
    std::printf("%s: measured=%ldx%ld expected=%dx%d\n", label,
                bounds.right - bounds.left, bounds.bottom - bounds.top, width, height);
    require(bounds.right - bounds.left == width && bounds.bottom - bounds.top == height, label);
}

int main() {
    std::setbuf(stdout, nullptr);
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    SetEnvironmentVariableA("RUST_LOG", "info");
    auto dll = LoadLibraryW(L"gpui_win_foreign.dll");
    if (!dll) std::printf("LoadLibrary error %lu\n", GetLastError());
    require(dll != nullptr, "loaded GPUI editor DLL");
    const auto create = symbol<void *(*)(HWND, float, float, float, const char *)>(dll, "gpui_win_create");
    const auto destroy = symbol<void (*)(void *)>(dll, "gpui_win_destroy");
    const auto child_of = symbol<HWND (*)(void *)>(dll, "gpui_win_child_hwnd");
    const auto resize = symbol<void (*)(void *, float, float, float)>(dll, "gpui_win_resize");
    const auto frame = symbol<void (*)(void *)>(dll, "gpui_win_request_frame");
    const auto activate = symbol<void (*)(void *, std::uint8_t)>(dll, "gpui_win_set_active");
    HWND parent = CreateWindowExW(0, L"STATIC", L"SOTF editor QA", WS_OVERLAPPEDWINDOW,
                                  0, 0, 800, 600, nullptr, nullptr, GetModuleHandleW(nullptr), nullptr);
    require(parent != nullptr, "created native host HWND");
    ShowWindow(parent, SW_SHOW);
    require(!create(parent, -0.1f, 100.0f, 1.0f, "invalid geometry"), "reject negative attach");
    void *context = create(parent, 320.0f, 200.0f, 1.0f, "SOTF editor QA");
    require(context != nullptr, "attached editor");
    const auto child = child_of(context);
    require(IsWindow(child) && GetParent(child) == parent &&
            (GetWindowLongPtrW(child, GWL_STYLE) & WS_CHILD), "editor is a native child of host");
    auto pump = [&] {
        for (int i = 0; i < 8; ++i) {
            MSG msg{};
            while (PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            frame(context);
            Sleep(12);
        }
    };
    pump();
    check_size(child, 320, 200, "attached bounds");
    resize(context, 300.0f, 170.0f, 1.5f);
    pump();
    check_size(child, 450, 255, "fractional scale");
    resize(context, -2.0f, 170.0f, 2.0f);
    pump();
    check_size(child, 450, 255, "negative width retained previous bounds");
    resize(context, 100.0f, -0.1f, 1.0f);
    pump();
    check_size(child, 450, 255, "negative height retained previous bounds");
    resize(context, 0.0f, 32.0f, 1.5f);
    pump();
    check_size(child, 1, 48, "minimized width");
    resize(context, 240.0f, 160.0f, 1.25f);
    pump();
    check_size(child, 300, 200, "restored size");
    resize(context, 280.0f, 160.0f, 1.0f);
    resize(context, 290.0f, 160.0f, 1.0f);
    Sleep(30);
    resize(context, 300.0f, 180.0f, 1.5f);
    pump();
    check_size(child, 450, 270, "later resize superseded the queued size");
    activate(context, 1);
    activate(context, 0);
    destroy(context);
    require(child_of(context) == nullptr && !IsWindow(child), "detach destroyed native child");
    require(IsWindow(parent), "host survived detach");
    context = create(parent, 100.0f, 50.0f, 1.0f, "reattach");
    require(context && GetParent(child_of(context)) == parent, "reattached to the same native host");
    destroy(context);
    DestroyWindow(parent);
    return 0;
}
