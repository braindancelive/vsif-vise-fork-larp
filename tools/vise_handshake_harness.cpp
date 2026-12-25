// Offline host-contract smoke test for the compiled VISF plugin. It never loads
// GTA, LARP, VISE core, or any downloaded binary: it calls our DLL's exports
// with sized fake host tables and deliberately unsupported target metadata.
#include <vise.h>

#include <windows.h>

#include <cstdio>
#include <cstring>

namespace {
int g_log_lines = 0;

void VISE_CALL capture_log(void *, vise_log_level_t level, vise_str_view_t message)
{
    ++g_log_lines;
    std::printf("[host log level=%d] %.*s\n", int(level), int(message.len), message.data);
}

bool same(vise_str_view_t value, const char *expected)
{
    const std::size_t len = std::strlen(expected);
    return value.data && value.len == len && std::memcmp(value.data, expected, len) == 0;
}

vise_status_t VISE_CALL fake_target_image(void *, vise_target_image_info_v1 *out)
{
    *out = {};
    out->size = sizeof(*out);
    out->coff_timestamp = 0x6AF783D4u;
    out->base_address = 0x7ff600000000ull;
    out->image_size = 0x0b060000ull;
    // Unsupported build wins validation before any game address is inspected.
    out->build = {"unsupported", 11};
    return VISE_OK;
}
} // namespace

int main(int argc, char **argv)
{
    if (argc != 2) {
        std::fprintf(stderr, "usage: vise_handshake_harness <visf-payload.dll>\n");
        return 2;
    }
    HMODULE module = LoadLibraryA(argv[1]);
    if (!module) {
        std::fprintf(stderr, "LoadLibrary failed: %lu\n", GetLastError());
        return 3;
    }
    using Entry = vise_status_t(VISE_CALL *)(const vise_host_api_v1 *, vise_plugin_info_v1 *);
    using Shutdown = void(VISE_CALL *)(const vise_host_api_v1 *);
    auto entry = reinterpret_cast<Entry>(GetProcAddress(module, "vise_plugin_init"));
    auto shutdown = reinterpret_cast<Shutdown>(GetProcAddress(module, "vise_plugin_shutdown"));
    if (!entry || !shutdown) {
        std::fprintf(stderr, "missing VISE 0.9.10 export (entry=%p shutdown=%p)\n",
                     reinterpret_cast<void *>(entry), reinterpret_cast<void *>(shutdown));
        return 4;
    }
    if (GetProcAddress(module, "bbc_mod_init")) {
        std::fprintf(stderr, "legacy bbc_mod_init export must not be present\n");
        return 5;
    }
    if (GetProcAddress(module, "vise_plugin_start_early")) {
        std::fprintf(stderr, "unreleased post-0.9.10 start_early export must not be present\n");
        return 5;
    }

    vise_host_api_v1 host{};
    host.size = sizeof(host);
    host.abi_major = VISE_ABI_MAJOR;
    host.abi_minor = VISE_ABI_MINOR;
    host.log = &capture_log;
    vise_plugin_info_v1 info{};

    if (entry(nullptr, &info) != VISE_ERR_INVALID_ARG ||
        entry(&host, nullptr) != VISE_ERR_INVALID_ARG) {
        std::fprintf(stderr, "null argument validation failed\n");
        return 6;
    }

    host.abi_minor = VISE_ABI_MINOR - 1;
    if (entry(&host, &info) != VISE_ERR_ABI_MISMATCH) {
        std::fprintf(stderr, "old ABI was not refused\n");
        return 7;
    }
    host.abi_minor = VISE_ABI_MINOR;
    const vise_status_t no_target = entry(&host, &info);
    if (no_target != VISE_ERR_UNAVAILABLE || info.abi_major != VISE_ABI_MAJOR ||
        info.abi_minor != VISE_ABI_MINOR || !same(info.name, "VISF Native VISE") ||
        !same(info.author, "fxceless / FrouDump / native VISE adaptation")) {
        std::fprintf(stderr, "missing-target refusal or metadata failed: status=%d\n",
                     int(no_target));
        return 8;
    }

    host.target_image = &fake_target_image;
    const vise_status_t failed = entry(&host, &info);
    if (failed != VISE_ERR_INTERNAL) {
        std::fprintf(stderr, "target failure was not reported by init: status=%d\n", int(failed));
        return 9;
    }
    shutdown(&host);
    if (g_log_lines < 3) {
        std::fprintf(stderr, "host log callback was not exercised: lines=%d\n", g_log_lines);
        return 10;
    }
    std::printf("VISF native VISE offline handshake passed; exported ABI=1.10; log lines=%d\n",
                g_log_lines);
    return 0;
}
