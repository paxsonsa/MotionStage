// A complete MotionStage host in C++ with no 3D software behind it. The same as examples/tiny_host.py,
// and it answers one call: tap the picture to focus on the floor.
//
//     cmake -B build && cmake --build build
//     MOTIONSTAGE_HUB=../hub/target/release/motionstage build/tiny_host
#include <chrono>
#include <cmath>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <thread>

#include "motionstage.hpp"

using namespace motionstage;
using V3 = std::array<float, 3>;

constexpr int W = 640, H = 360;
static volatile std::sig_atomic_t running = 1;

static V3 turn(const std::array<float, 4>& q, const V3& v) {
    const auto [x, y, z, w] = q;
    const float tx = 2 * (y * v[2] - z * v[1]), ty = 2 * (z * v[0] - x * v[2]), tz = 2 * (x * v[1] - y * v[0]);
    return {v[0] + w * tx + y * tz - z * ty, v[1] + w * ty + z * tx - x * tz, v[2] + w * tz + x * ty - y * tx};
}

// How far along the view axis the floor is at u, v, which go from 0 to 1 from the top left. Negative for sky.
static float floor_at(const Pose& cam, float focal, float u, float v, V3& ray) {
    const float half = 18 / focal;
    ray = turn(cam.rotation, {(2 * u - 1) * half, (1 - 2 * v) * half * H / W, -1});
    return ray[1] < -0.02f ? -cam.position[1] / ray[1] : -1;
}

static void draw(const Pose& cam, float focal, std::vector<std::uint8_t>& out) {
    out.resize(W * H * 4);
    std::uint8_t* p = out.data();
    V3 ray;
    for (int j = 0; j < H; ++j)
        for (int i = 0; i < W; ++i, p += 4) {
            const float k = floor_at(cam, focal, (i + 0.5f) / W, (j + 0.5f) / H, ray);
            const int x = static_cast<int>(std::floor(cam.position[0] + k * ray[0])), z = static_cast<int>(std::floor(cam.position[2] + k * ray[2]));
            const std::uint32_t c = k < 0 ? 0x5a7fa8 : (x + z) & 1 ? 0xc8c0b0 : 0x404448;
            p[0] = c >> 16 & 255, p[1] = c >> 8 & 255, p[2] = c & 255, p[3] = 255;
        }
}

int main() {
    std::signal(SIGINT, [](int) { running = 0; });
    std::signal(SIGTERM, [](int) { running = 0; });
    const char* binary = std::getenv("MOTIONSTAGE_HUB");
    const char* data = std::getenv("MOTIONSTAGE_DATA");
    if (!binary) return std::printf("Set MOTIONSTAGE_HUB to the hub program\n"), 1;

    Hub hub;
    Host host;
    HubOptions options;
    options.binary = binary;
    options.name = "Tiny C++ host";
    options.data_dir = data ? data : "build/tiny_host_data";
    Error e = hub.start(options);
    if (!e) e = host.connect("Tiny C++ host", hub.info());
    if (!e) e = host.publish("Checkers", Json::object({{"cam", camera("Camera", double(W) / H)}}),
                             Json::object({{"fps", 24}, {"start", 1}, {"end", 240}}), options.data_dir + "/takes", {"pick"});
    if (e) return std::printf("%s\n", e.message.c_str()), 1;

    Pose cam;
    cam.position = {0, 1.6f, 0};
    host.send_pose(host.handle("cam"), cam.position, cam.rotation);
    auto focal = [&] { return static_cast<float>(host.stage()["subjects"]["cam"]["channels"]["focal"]["value"].number(35)); };
    host.on_call = [&](const std::string& method, const Json& p, const std::string&) -> Result {
        if (method != "host.pick") return {{}, {"unknown", "No method called " + method}};
        V3 ray;
        const float depth = floor_at(cam, focal(), static_cast<float>(p["u"].number()), static_cast<float>(p["v"].number()), ray);
        if (depth < 0) return {Json::object({{"hit", false}}), {}};
        return {Json::object({{"hit", true}, {"depth", depth}, {"name", "Floor"}}), {}};
    };

    const Json link = host.request("hub.pairing").value;
    std::printf("Pick 'Checkers' in the app and enter %s, or open %s\n", link["code"].text().c_str(), link["url"].text().c_str());
    std::printf("Watch it at %s\n", hub.info()["page"].text().c_str());
    std::fflush(stdout);

    std::vector<std::uint8_t> pixels;
    auto next = std::chrono::steady_clock::now();
    while (running && host.closed().empty()) {
        host.poll();
        for (const Pose& p : host.take_poses()) cam = p;
        const Json& view = host.stage()["views"]["cam"];
        const auto now = std::chrono::steady_clock::now();
        if (!view.is_null() && host.can_send_pixels() && now >= next) {
            next = now + std::chrono::microseconds(static_cast<int>(1e6 / view["fps"].number(30)));
            draw(cam, focal(), pixels);
            host.send_pixels(host.handle("cam"), W, H, pixels.data(), cam.t);
            cam.t = 0;
        }
        std::this_thread::sleep_for(std::chrono::milliseconds(2));
    }
}
