// Offline ABI guard for the native bridge. Build against VISE 0.9.10 and run
// on a normal development shell; it reads no game process or game file.
#include <vise.h>
#include <vise/game_ui.hpp>

#include <cstddef>
#include <cstdio>

int main()
{
    constexpr auto game_ui_size = sizeof(vise_gameui_api_v1);
    std::printf("vise_target_image_info_v1 size=%zu base=%zu size_field=%zu build=%zu\n",
                sizeof(vise_target_image_info_v1),
                offsetof(vise_target_image_info_v1, base_address),
                offsetof(vise_target_image_info_v1, image_size),
                offsetof(vise_target_image_info_v1, build));
    std::printf("vise_plugin_info_v1 size=%zu name=%zu version=%zu author=%zu\n",
                sizeof(vise_plugin_info_v1),
                offsetof(vise_plugin_info_v1, name),
                offsetof(vise_plugin_info_v1, version),
                offsetof(vise_plugin_info_v1, author));
    std::printf("vise_host_api_v1 size=%zu ctx=%zu log=%zu target_image=%zu\n",
                sizeof(vise_host_api_v1),
                offsetof(vise_host_api_v1, ctx),
                offsetof(vise_host_api_v1, log),
                offsetof(vise_host_api_v1, target_image));
    std::printf("vise_gameui_api_v1 size=%zu version=%u ctx=%zu app_add=%zu app_remove=%zu "
                "picture_release=%zu app_poll=%zu picture_rgba=%zu\n",
                game_ui_size,
                unsigned{VISE_GAMEUI_API_VERSION},
                offsetof(vise_gameui_api_v1, ctx),
                offsetof(vise_gameui_api_v1, phone_app_add),
                offsetof(vise_gameui_api_v1, phone_app_remove),
                offsetof(vise_gameui_api_v1, picture_release),
                offsetof(vise_gameui_api_v1, phone_app_poll),
                offsetof(vise_gameui_api_v1, picture_rgba));
    return !(sizeof(vise_target_image_info_v1) == 40 &&
             offsetof(vise_target_image_info_v1, base_address) == 8 &&
             offsetof(vise_target_image_info_v1, image_size) == 16 &&
             offsetof(vise_target_image_info_v1, build) == 24 &&
             sizeof(vise_plugin_info_v1) == 56 &&
             offsetof(vise_plugin_info_v1, name) == 8 &&
             sizeof(vise_host_api_v1) >= 104 &&
             offsetof(vise_host_api_v1, log) == 16 &&
             offsetof(vise_host_api_v1, target_image) == 96 &&
             VISE_GAMEUI_API_VERSION == 1 &&
             offsetof(vise_gameui_api_v1, phone_app_add) == 144 &&
             offsetof(vise_gameui_api_v1, phone_app_remove) == 152 &&
             offsetof(vise_gameui_api_v1, picture_release) == 296 &&
             offsetof(vise_gameui_api_v1, phone_app_poll) == 384 &&
             offsetof(vise_gameui_api_v1, picture_rgba) == 592 &&
             game_ui_size >= 600);
}
