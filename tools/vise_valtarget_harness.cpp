// Reproduces native VISE initialization against an allocated, non-executable
// dummy image. Validation reaches handler-byte checks and must refuse all
// hooks without touching GTA/LARP.
#include <vise.h>
#include <windows.h>

#include <cstdio>
#include <cstdint>
#include <cstring>

namespace {
void *g_dummy_image = nullptr;

void VISE_CALL host_log(void *, vise_log_level_t level, vise_str_view_t message)
{
    std::printf("[host %d] %.*s\n", int(level), int(message.len), message.data);
}

vise_status_t VISE_CALL valid_target(void *, vise_target_image_info_v1 *out)
{
    *out = {};
    out->size = sizeof(*out);
    out->coff_timestamp = 0x6AF783D4u;
    out->base_address = reinterpret_cast<std::uint64_t>(g_dummy_image);
    out->image_size = 0x0A010000u;
    static constexpr char build[] = "1.0.2.1";
    out->build = {build, sizeof(build) - 1};
    return VISE_OK;
}
} // namespace

int main(int argc, char **argv)
{
    if (argc < 2 || argc > 3) return 2;
    const bool force_enabled = argc == 3 && std::strcmp(argv[2], "enabled") == 0;
    if (force_enabled) {
        _putenv_s("BBC_MOD_INTIMACY", "1");
    } else {
        _putenv_s("BBC_MOD_INTIMACY", "");
    }
    HMODULE module = LoadLibraryA(argv[1]);
    if (!module) return 3;
    using Entry = vise_status_t(VISE_CALL *)(const vise_host_api_v1 *, vise_plugin_info_v1 *);
    auto entry = reinterpret_cast<Entry>(GetProcAddress(module, "vise_plugin_init"));
    if (!entry) return 4;
    constexpr SIZE_T dummy_size = 0x0A010000u;
    g_dummy_image = VirtualAlloc(nullptr, dummy_size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    if (!g_dummy_image) return 5;
    vise_host_api_v1 host{};
    host.size = sizeof(host);
    host.abi_major = VISE_ABI_MAJOR;
    host.abi_minor = VISE_ABI_MINOR;
    host.log = &host_log;
    host.target_image = &valid_target;
    vise_plugin_info_v1 info{};
    std::printf("calling init in %s mode with adjacent readable dummy bytes...\n",
                force_enabled ? "enabled" : "dormant");
    std::fflush(stdout);
    const auto status = entry(&host, &info);
    const auto expected = force_enabled ? VISE_ERR_INTERNAL : VISE_OK;
    std::printf("init returned %d (expected %d)\n", int(status), int(expected));
    return status == expected ? 0 : 5;
}
