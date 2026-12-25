#include <vise.hpp>

#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>

#include <algorithm>
#include <atomic>
#include <charconv>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <string>
#include <string_view>

namespace {

constexpr const char *kVersion = "0.1.0";

struct AutomationStatus {
    uint32_t size;
    uint32_t version;
    uint32_t scene_active;
    uint32_t interrupted;
    uint32_t pack_index;
    uint32_t pack_count;
    uint32_t stage_index;
    uint32_t stage_count;
    uint64_t session;
};

struct AutomationApi {
    uint32_t size;
    uint32_t version;
    uint32_t(VISE_CALL *get_status)(AutomationStatus *);
    uint32_t(VISE_CALL *advance)();
    void(VISE_CALL *heartbeat)(uint32_t, uint32_t);
    void(VISE_CALL *clear_lease)();
    void(VISE_CALL *end_now)();
};

enum UiState : int { Waiting = 0, Running = 1, Paused = 2, Stopped = 3, Disabled = 4 };

std::atomic<bool> g_enabled{true};
std::atomic<bool> g_show_ui{false};
std::atomic<uint32_t> g_vk_pause{'P'};
std::atomic<uint32_t> g_vk_skip{VK_F5};
std::atomic<uint32_t> g_vk_ui{VK_F1};
std::atomic<uint32_t> g_vk_end{VK_BACK};
std::atomic<uint32_t> g_transition_ms{8000};
std::atomic<uint32_t> g_ui_state{Waiting};
std::atomic<uint32_t> g_ui_pack{0}, g_ui_packs{0}, g_ui_stage{0}, g_ui_stages{0};
std::atomic<bool> g_pending_pause{false}, g_pending_skip{false}, g_pending_end{false};
const vise_host_api_v1 *g_host = nullptr;
vise_handle_t g_tick{}, g_key{}, g_hud{};
const AutomationApi *g_api = nullptr;

std::string g_path_cfg, g_pause_label = "P", g_skip_label = "F5", g_ui_label = "F1", g_end_label = "Backspace";
uint64_t g_last_tick_ms = 0;
uint64_t g_last_advance_ms = 0;
uint64_t g_last_wait_log_ms = 0;
uint64_t g_session = 0;
bool g_session_active = false;
bool g_paused = false;
bool g_stopped = false;

std::string trim(std::string s)
{
    const auto first = s.find_first_not_of(" \t\r\n");
    if (first == std::string::npos) return {};
    return s.substr(first, s.find_last_not_of(" \t\r\n") - first + 1);
}

std::string config_path()
{
    wchar_t buf[32768]{};
    const DWORD n = GetModuleFileNameW(nullptr, buf, static_cast<DWORD>(std::size(buf)));
    if (n == 0 || n >= std::size(buf)) return {};
    std::wstring path(buf, n);
    path = path.substr(0, path.find_last_of(L"\\/"));
    if (path.size() >= 4 && _wcsicmp(path.c_str() + path.size() - 3, L"bin") == 0)
        path = path.substr(0, path.find_last_of(L"\\/"));
    path += L"\\visf-automode.ini";
    const int bytes = WideCharToMultiByte(CP_UTF8, 0, path.c_str(), -1, nullptr, 0, nullptr, nullptr);
    std::string out(bytes > 0 ? bytes - 1 : 0, '\0');
    if (bytes > 1) WideCharToMultiByte(CP_UTF8, 0, path.c_str(), -1, out.data(), bytes, nullptr, nullptr);
    return out;
}

uint32_t parse_vk(const std::string &raw, uint32_t fallback)
{
    const std::string s = trim(raw);
    std::string up;
    for (unsigned char c : s) up.push_back(static_cast<char>(std::toupper(c)));
    if (up.rfind("0X", 0) == 0) {
        unsigned value = 0;
        const auto result = std::from_chars(up.data() + 2, up.data() + up.size(), value, 16);
        if (result.ec == std::errc{} && value <= 0xFF && value != 0) return value;
    }
    if (up == "BACKSPACE") return VK_BACK;
    if (up == "PAUSE") return VK_PAUSE;
    if (up == "RIGHTBRACKET") return VK_OEM_6;
    if (up.size() >= 2 && up[0] == 'F') {
        int n = 0;
        const auto result = std::from_chars(up.data() + 1, up.data() + up.size(), n);
        if (result.ec == std::errc{} && n >= 1 && n <= 12) return VK_F1 + n - 1;
    }
    if (up.size() == 1 && std::isalnum(static_cast<unsigned char>(up[0]))) return up[0];
    return fallback;
}

std::string vk_label(uint32_t vk)
{
    if (vk >= VK_F1 && vk <= VK_F12) return "F" + std::to_string(vk - VK_F1 + 1);
    if (vk == VK_BACK) return "Backspace";
    if (vk == VK_PAUSE) return "Pause";
    if (vk >= 'A' && vk <= 'Z') return std::string(1, static_cast<char>(vk));
    char b[8]{};
    std::snprintf(b, sizeof(b), "0x%02X", vk);
    return b;
}

void load_config()
{
    g_path_cfg = config_path();
    std::ifstream in(g_path_cfg);
    if (!in) return;
    std::string line;
    while (std::getline(in, line)) {
        const auto cut = line.find_first_of(";#");
        if (cut != std::string::npos) line.resize(cut);
        const auto eq = line.find('=');
        if (eq == std::string::npos) continue;
        const std::string key = trim(line.substr(0, eq));
        const std::string val = trim(line.substr(eq + 1));
        if (key == "enabled") g_enabled.store(val == "1" || val == "true" || val == "on");
        else if (key == "transition_ms") {
            int n = 8000;
            const auto result = std::from_chars(val.data(), val.data() + val.size(), n);
            if (result.ec == std::errc{}) g_transition_ms.store(std::clamp(n, 1500, 600000));
        } else if (key == "pause_key") g_vk_pause.store(parse_vk(val, 'P'));
        else if (key == "skip_key") g_vk_skip.store(parse_vk(val, VK_F5));
        else if (key == "ui_key") g_vk_ui.store(parse_vk(val, VK_F1));
        else if (key == "end_key") g_vk_end.store(parse_vk(val, VK_BACK));
    }
    g_pause_label = vk_label(g_vk_pause.load());
    g_skip_label = vk_label(g_vk_skip.load());
    g_ui_label = vk_label(g_vk_ui.load());
    g_end_label = vk_label(g_vk_end.load());
}

uint64_t now_ms() { return GetTickCount64(); }

void log(vise_log_level_t level, const std::string &text)
{
    if (g_host) vise::Host(g_host).log(level, text);
}

const AutomationApi *resolve_api()
{
    HMODULE module = GetModuleHandleW(L"visf.asi");
    if (!module) module = GetModuleHandleW(L"visf");
    if (!module) return nullptr;
    using Getter = const AutomationApi *(VISE_CALL *)();
    const auto getter = reinterpret_cast<Getter>(GetProcAddress(module, "visf_get_automation_api_v1"));
    if (!getter) return nullptr;
    const AutomationApi *api = getter();
    if (!api || api->size < sizeof(AutomationApi) || api->version != 1 || !api->get_status ||
        !api->advance || !api->heartbeat || !api->clear_lease || !api->end_now)
        return nullptr;
    return api;
}

void VISE_CALL on_key(void *, uint32_t vk, int32_t down, uint32_t modifiers)
{
    if (!down || (modifiers & VISE_KEY_MOD_REPEAT)) return;
    if (vk == g_vk_ui.load(std::memory_order_relaxed)) {
        g_show_ui.store(!g_show_ui.load(std::memory_order_relaxed), std::memory_order_relaxed);
    } else if (vk == g_vk_pause.load(std::memory_order_relaxed)) {
        g_pending_pause.store(true, std::memory_order_release);
    } else if (vk == g_vk_skip.load(std::memory_order_relaxed)) {
        g_pending_skip.store(true, std::memory_order_release);
    } else if (vk == g_vk_end.load(std::memory_order_relaxed)) {
        g_pending_end.store(true, std::memory_order_release);
    }
}

void publish_ui(UiState state, const AutomationStatus &s)
{
    g_ui_state.store(state, std::memory_order_relaxed);
    g_ui_pack.store(s.pack_index, std::memory_order_relaxed);
    g_ui_packs.store(s.pack_count, std::memory_order_relaxed);
    g_ui_stage.store(s.stage_index, std::memory_order_relaxed);
    g_ui_stages.store(s.stage_count, std::memory_order_relaxed);
}

void VISE_CALL on_tick(void *, double)
{
    const uint64_t now = now_ms();
    AutomationStatus s{sizeof(s), 1};
    if (!g_enabled.load(std::memory_order_acquire)) {
        if (g_api) g_api->clear_lease();
        publish_ui(Disabled, s);
        g_last_tick_ms = now;
        return;
    }
    if (!g_api) g_api = resolve_api();
    if (!g_api || !g_api->get_status(&s)) {
        publish_ui(Waiting, s);
        g_last_tick_ms = now;
        if (now - g_last_wait_log_ms >= 5000) {
            g_last_wait_log_ms = now;
            log(VISE_LOG_WARN, "visf-automode: waiting for visf.asi automation API v1");
        }
        return;
    }

    if (g_pending_end.exchange(false, std::memory_order_acq_rel)) {
        if (s.scene_active) {
            g_api->end_now();
            log(VISE_LOG_INFO, "visf-automode: ended scene with configured end key");
        }
        g_api->clear_lease();
        g_session_active = false;
        g_stopped = false;
        s.scene_active = 0;
    }

    if (!s.scene_active) {
        if (g_session_active) log(VISE_LOG_INFO, "visf-automode: VISF scene ended; Auto Mode stopped");
        g_api->clear_lease();
        g_session_active = false;
        g_paused = false;
        g_stopped = false;
        publish_ui(Waiting, s);
        g_last_tick_ms = now;
        return;
    }

    if (!g_session_active || g_session != s.session) {
        g_session = s.session;
        g_session_active = true;
        g_paused = false;
        g_stopped = false;
        g_last_advance_ms = now;
        log(VISE_LOG_INFO, "visf-automode: attached to VISF scene " + std::to_string(s.session) +
                               ", interval=" + std::to_string(g_transition_ms.load()) + "ms");
    } else if (g_last_tick_ms && now - g_last_tick_ms > 700) {
        g_stopped = true;
        g_api->clear_lease();
        log(VISE_LOG_WARN, "visf-automode: stopped after game tick interruption");
    }
    g_last_tick_ms = now;

    int32_t menu_open = 0;
    if (g_host && vise::Host(g_host).is_menu_open(&menu_open) == VISE_OK && menu_open) {
        if (!g_stopped) log(VISE_LOG_INFO, "visf-automode: stopped when VISE menu opened");
        g_stopped = true;
    }
    if (s.interrupted) {
        if (!g_stopped) log(VISE_LOG_INFO, "visf-automode: stopped by game pause/interruption");
        g_stopped = true;
    }
    if (g_stopped) {
        g_api->clear_lease();
        publish_ui(Stopped, s);
        return;
    }

    // Hold a renewable lease while Auto Mode owns the scene. If this process
    // stops ticking, VISF restores prompts/panel and camera after 500 ms.
    g_api->heartbeat(1, 1);

    if (g_pending_pause.exchange(false, std::memory_order_acq_rel)) {
        g_paused = !g_paused;
        if (!g_paused) g_last_advance_ms = now;
        log(VISE_LOG_INFO, std::string("visf-automode: ") + (g_paused ? "paused" : "resumed"));
    }
    if (g_pending_skip.exchange(false, std::memory_order_acq_rel)) {
        const uint32_t moved = g_api->advance();
        g_last_advance_ms = now;
        log(VISE_LOG_INFO, std::string("visf-automode: manual skip") + (moved ? " advanced" : " had no next stage"));
    } else if (!g_paused && now - g_last_advance_ms >= g_transition_ms.load(std::memory_order_relaxed)) {
        g_api->advance();
        g_last_advance_ms = now;
        // API switch changes Session; refresh counters for HUD immediately.
        g_api->get_status(&s);
    }
    g_api->get_status(&s);
    publish_ui(g_paused ? Paused : Running, s);
}

std::string_view view(const std::string &s) { return {s.data(), s.size()}; }

void VISE_CALL on_hud(void *, const vise_draw_api_v1 *draw)
{
    if (!g_show_ui.load(std::memory_order_relaxed) || !draw || draw->size < sizeof(vise_draw_api_v1) ||
        !draw->draw_rect || !draw->draw_text)
        return;
    const float x = 22.0f, y = 22.0f, w = 410.0f, h = 136.0f;
    draw->draw_rect(draw->ctx, x, y, w, h, 0.035f, 0.05f, 0.085f, 0.88f, 8.0f);
    draw->draw_rect_outline(draw->ctx, x, y, w, h, 0.35f, 0.58f, 0.95f, 0.9f, 8.0f, 1.5f);
    const char *state = "WAITING FOR VISF SCENE";
    switch (g_ui_state.load(std::memory_order_relaxed)) {
    case Running: state = "RUNNING"; break;
    case Paused: state = "PAUSED"; break;
    case Stopped: state = "STOPPED — GAME INTERRUPTED"; break;
    case Disabled: state = "DISABLED IN CONFIG"; break;
    default: break;
    }
    auto text = [&](float tx, float ty, const std::string &s, float scale, float r, float g, float b, float a) {
        const auto sv = view(s);
        draw->draw_text(draw->ctx, tx, ty, {sv.data(), sv.size()}, scale, r, g, b, a, VISE_TEXT_ALIGN_LEFT);
    };
    text(x + 16, y + 12, "VISF AUTO MODE", 1.25f, 0.94f, 0.96f, 1.0f, 1.0f);
    text(x + 16, y + 40, state, 1.0f, g_ui_state.load() == Paused ? 1.0f : 0.60f,
         g_ui_state.load() == Running ? 1.0f : 0.72f, 0.76f, 1.0f);
    char metrics[128]{};
    std::snprintf(metrics, sizeof(metrics), "Pack %u/%u   Stage %u/%u   Interval %.1fs",
                  g_ui_pack.load(), std::max(1u, g_ui_packs.load()), g_ui_stage.load(),
                  std::max(1u, g_ui_stages.load()), g_transition_ms.load() / 1000.0);
    text(x + 16, y + 66, metrics, 0.92f, 0.82f, 0.88f, 0.98f, 1.0f);
    text(x + 16, y + 96, g_pause_label + " pause/resume   " + g_skip_label + " skip   " + g_end_label + " end   " +
                              g_ui_label + " hide", 0.72f, 0.68f, 0.73f, 0.84f, 1.0f);
}

void clear_runtime()
{
    if (g_api) {
        g_api->clear_lease();
        g_api = nullptr;
    }
}
} // namespace

VISE_PLUGIN_ENTRY(const vise_host_api_v1 *host, vise_plugin_info_v1 *info)
{
    vise::Host api(host);
    const auto checked = api.check();
    if (checked != VISE_OK) return checked;
    const auto filled = vise::fill_info(info, "visf-automode", kVersion, "braindancelive");
    if (filled != VISE_OK) return filled;
    g_host = host;
    load_config();
    api.log(VISE_LOG_INFO, "visf-automode " + std::string(kVersion) + " loading; interval=" +
                               std::to_string(g_transition_ms.load()) + "ms, enabled=" +
                               (g_enabled.load() ? "1" : "0") + ", config=" +
                               (g_path_cfg.empty() ? "<defaults>" : g_path_cfg));
    auto status = api.register_tick(&on_tick, nullptr, &g_tick);
    if (status != VISE_OK) return status;
    status = api.register_key(&on_key, nullptr, &g_key);
    if (status != VISE_OK) {
        api.unregister_tick(g_tick);
        return status;
    }
    status = api.register_hud(&on_hud, nullptr, &g_hud);
    if (status != VISE_OK) {
        api.log(VISE_LOG_WARN, "visf-automode: HUD unavailable; timer and keys still active");
        g_hud = {};
    }
    return VISE_OK;
}

VISE_PLUGIN_SHUTDOWN(const vise_host_api_v1 *host)
{
    clear_runtime();
    vise::Host api(host);
    if (g_hud.id) api.unregister_hud(g_hud);
    if (g_key.id) api.unregister_key(g_key);
    if (g_tick.id) api.unregister_tick(g_tick);
    api.log(VISE_LOG_INFO, "visf-automode unloaded");
}
