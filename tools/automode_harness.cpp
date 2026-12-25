// Offline contract test: loads the compiled VISF and Auto Mode DLLs, exercises
// the versioned automation table, registers fake host callbacks, toggles HUD
// visibility and verifies clean unregister. No game process is involved.
#include <vise.h>
#include <windows.h>

#include <cstdio>
#include <cstring>

namespace {
vise_tick_fn tick_fn = nullptr;
vise_key_fn key_fn = nullptr;
vise_hud_fn hud_fn = nullptr;
void *tick_user = nullptr, *key_user = nullptr, *hud_user = nullptr;
int logs = 0, ticks_unregistered = 0, keys_unregistered = 0, huds_unregistered = 0;
int rects = 0, texts = 0;

void VISE_CALL log_fn(void *, vise_log_level_t, vise_str_view_t message)
{
    ++logs;
    std::printf("[%d] %.*s\n", logs, int(message.len), message.data);
}
vise_status_t VISE_CALL reg_tick(void *, vise_tick_fn fn, void *user, vise_handle_t *h)
{
    tick_fn = fn; tick_user = user; *h = {1, 1}; return VISE_OK;
}
vise_status_t VISE_CALL unreg_tick(void *, vise_handle_t) { ++ticks_unregistered; return VISE_OK; }
vise_status_t VISE_CALL reg_key(void *, vise_key_fn fn, void *user, vise_handle_t *h)
{
    key_fn = fn; key_user = user; *h = {2, 1}; return VISE_OK;
}
vise_status_t VISE_CALL unreg_key(void *, vise_handle_t) { ++keys_unregistered; return VISE_OK; }
vise_status_t VISE_CALL reg_hud(void *, vise_hud_fn fn, void *user, vise_handle_t *h)
{
    hud_fn = fn; hud_user = user; *h = {3, 1}; return VISE_OK;
}
vise_status_t VISE_CALL unreg_hud(void *, vise_handle_t) { ++huds_unregistered; return VISE_OK; }

void VISE_CALL rect(void *, float, float, float, float, float, float, float, float, float) { ++rects; }
void VISE_CALL rect_outline(void *, float, float, float, float, float, float, float, float, float, float) {}
void VISE_CALL line(void *, float, float, float, float, float, float, float, float, float) {}
void VISE_CALL text(void *, float, float, vise_str_view_t, float, float, float, float, float, int32_t) { ++texts; }
void VISE_CALL measure(void *, vise_str_view_t, float, float *, float *) {}

struct Api {
    uint32_t size, version;
    uint32_t(VISE_CALL *status)(void *);
    uint32_t(VISE_CALL *advance)();
    uint32_t(VISE_CALL *retreat)();
    void(VISE_CALL *heartbeat)(uint32_t, uint32_t);
    void(VISE_CALL *clear)();
    void(VISE_CALL *end)();
};

template <typename T> T export_at(HMODULE m, const char *name)
{
    return reinterpret_cast<T>(GetProcAddress(m, name));
}
} // namespace

int main(int argc, char **argv)
{
    if (argc != 3) return 2;
    HMODULE visf = LoadLibraryA(argv[1]);
    if (!visf) { std::fprintf(stderr, "VISF LoadLibrary %lu\n", GetLastError()); return 3; }
    using Getter = const Api *(VISE_CALL *)();
    auto getter = export_at<Getter>(visf, "visf_get_automation_api_v1");
    if (!getter) return 4;
    const Api *a = getter();
    if (!a || a->size != sizeof(Api) || a->version != 2 || !a->advance || !a->retreat || !a->heartbeat || !a->clear || !a->end) return 5;
    a->heartbeat(1, 1);
    a->clear();
    if (a->advance() != 0) return 6;
    if (a->retreat() != 0) return 6;
    a->end();

    HMODULE mod = LoadLibraryA(argv[2]);
    if (!mod) { std::fprintf(stderr, "AutoMode LoadLibrary %lu\n", GetLastError()); return 7; }
    using Entry = vise_status_t(VISE_CALL *)(const vise_host_api_v1 *, vise_plugin_info_v1 *);
    using Down = void(VISE_CALL *)(const vise_host_api_v1 *);
    auto entry = export_at<Entry>(mod, "vise_plugin_init");
    auto down = export_at<Down>(mod, "vise_plugin_shutdown");
    if (!entry || !down) return 8;
    vise_host_api_v1 host{};
    host.size = sizeof(host); host.abi_major = 1; host.abi_minor = 10;
    host.log = &log_fn; host.register_tick = &reg_tick; host.unregister_tick = &unreg_tick;
    host.register_key = &reg_key; host.unregister_key = &unreg_key;
    host.register_hud = &reg_hud; host.unregister_hud = &unreg_hud;
    vise_plugin_info_v1 info{};
    if (entry(&host, &info) != VISE_OK || !tick_fn || !key_fn || !hud_fn) return 9;
    vise_draw_api_v1 draw{};
    draw.size = sizeof(draw); draw.ctx = &draw;
    draw.draw_rect = &rect; draw.draw_rect_outline = &rect_outline; draw.draw_line = &line;
    draw.draw_text = &text; draw.measure_text = &measure;
    hud_fn(hud_user, &draw);
    if (rects != 0 || texts != 0) return 10; // hidden unless requested
    tick_fn(tick_user, 1.0 / 60.0);
    key_fn(key_user, VK_OEM_5, 1, 0);
    tick_fn(tick_user, 1.0 / 60.0);
    key_fn(key_user, VK_RCONTROL, 1, 0);
    hud_fn(hud_user, &draw);
    if (rects != 1 || texts < 3) return 10;
    down(&host);
    if (ticks_unregistered != 1 || keys_unregistered != 1 || huds_unregistered != 1) return 11;
    std::printf("Auto Mode offline contract passed; API=%u bytes v%u, logs=%d, HUD rect=%d text=%d\n",
                a->size, a->version, logs, rects, texts);
    return 0;
}
