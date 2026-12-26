// Runs by itself. With MOTIONSTAGE_HUB set it also talks to that hub.
#include <chrono>
#include <clocale>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <string>
#include <thread>

#ifndef _WIN32
#include <unistd.h>
#endif

#include "motionstage.hpp"

using namespace motionstage;

static int failures = 0;
#define EXPECT(x) ((x) ? void() : (void)(++failures, std::printf("%s:%d: not true: %s\n", __FILE__, __LINE__, #x)))

using V3 = std::array<float, 3>;

static V3 turn(const std::array<float, 4>& q, const V3& v) {
    const auto [x, y, z, w] = q;
    const float tx = 2 * (y * v[2] - z * v[1]), ty = 2 * (z * v[0] - x * v[2]), tz = 2 * (x * v[1] - y * v[0]);
    return {v[0] + w * tx + y * tz - z * ty, v[1] + w * ty + z * tx - x * tz, v[2] + w * tz + x * ty - y * tx};
}

static bool near(const V3& a, const V3& b) {
    return std::fabs(a[0] - b[0]) + std::fabs(a[1] - b[1]) + std::fabs(a[2] - b[2]) < 1e-4f;
}

static void json() {
    Json j;
    // Microsoft's compiler cannot take a raw string inside a macro.
    const char* text = R"( {"b":[1,-2.5,3e2,0.1,1766440000,123456789012345678,1e-7],"a":{"x":null,"y":true},"s":"a\"\\\n\u00e9\ud83c\udfa5"} )";
    EXPECT(Json::parse(text, j));
    EXPECT(j["b"][1].number() == -2.5 && j["b"][2].number() == 300 && j["b"][3].number() == 0.1);
    EXPECT(j["b"][5].number() == 123456789012345678.0 && j["b"][6].number() == 1e-7);
    EXPECT(j["a"]["y"].boolean() && j["a"]["x"].is_null() && j["no"]["such"][3].is_null() && j["no"].number(7) == 7);
    EXPECT(j["s"].text() == "a\"\\\n\xc3\xa9\xf0\x9f\x8e\xa5");
    EXPECT(j.members()[0].first == "b");
    Json again;
    EXPECT(Json::parse(j.dump(), again) && again.dump() == j.dump());
    EXPECT(Json(0.1).dump() == "0.1" && Json(35).dump() == "35" && Json(1.0 / 3).dump() == "0.33333333333333331");
    EXPECT(Json(std::nan("")).dump() == "null" && Json(true).dump() == "true" && Json(Json::Array{}).dump() == "[]");
    for (const char* bad : {"", "{", "[1,", "{\"a\"}", "tru", "1 2", "\"a", "[,1]", "-", "{\"a\":1,}"}) EXPECT(!Json::parse(bad, again));
    EXPECT(!Json::parse(std::string(5000, '['), again));
    j.set("a", 5).set("new", "x");
    j.erase("b");
    EXPECT(j["a"].number() == 5 && j["new"].text() == "x" && j["b"].is_null());
    // In half of Europe the C library writes 0,1.
    if (std::setlocale(LC_ALL, "de_DE.UTF-8")) {
        EXPECT(Json(0.1).dump() == "0.1");
        EXPECT(Json::parse("[0.12345678901234567]", again) && again[0].number() == 0.12345678901234567);
        std::setlocale(LC_ALL, "C");
    }
}

static void space() {
    const float s = std::sqrt(0.5f);
    Pose p;
    p.position = {1, 2, -3};  // a metre to the right, two up, three ahead
    Pose z = p, u = p;
    to_z_up(z);
    to_unreal(u);
    EXPECT(near(z.position, {1, 3, 2}));
    EXPECT(near(turn(z.rotation, {0, 0, -1}), {0, 1, 0}) && near(turn(z.rotation, {0, 1, 0}), {0, 0, 1}));
    EXPECT(near(u.position, {300, 100, 200}));
    EXPECT(near(turn(u.rotation, {1, 0, 0}), {1, 0, 0}) && near(turn(u.rotation, {0, 0, 1}), {0, 0, 1}));

    // Whatever way a camera looks, its view and up directions must arrive as the same directions.
    for (const std::array<float, 4>& q : {std::array<float, 4>{0, s, 0, s}, {s, 0, 0, s}, {0, 0, s, s}, {0.5f, -0.5f, 0.5f, 0.5f}, {0.1f, 0.7f, -0.1f, 0.7f}}) {
        Pose c;
        c.rotation = q;
        const V3 ahead = turn(q, {0, 0, -1}), up = turn(q, {0, 1, 0});
        z = u = c;
        to_z_up(z);
        to_unreal(u);
        EXPECT(near(turn(z.rotation, {0, 0, -1}), {ahead[0], -ahead[2], ahead[1]}));
        EXPECT(near(turn(z.rotation, {0, 1, 0}), {up[0], -up[2], up[1]}));
        EXPECT(near(turn(u.rotation, {1, 0, 0}), {-ahead[2], ahead[0], ahead[1]}));
        EXPECT(near(turn(u.rotation, {0, 0, 1}), {-up[2], up[0], up[1]}));
        from_z_up(z);
        from_unreal(u);
        EXPECT(near(turn(z.rotation, {0, 0, -1}), ahead) && near(turn(u.rotation, {0, 1, 0}), up));
    }
}

static void session(const char* binary) {
    Hub hub;
    EXPECT(hub.start({"/no/such/hub"}).code == "start" && !hub.running());
    HubOptions o;
    o.binary = binary;
    o.name = "C++ \"test\"";
    o.data_dir = (std::filesystem::temp_directory_path() / "motionstage-cpp-test").string();
    o.port = 0;
    o.extra = {"--no-discovery"};
    const Error e = hub.start(o);
    EXPECT(!e && hub.running());
    if (e) return (void)std::printf("%s\n", e.message.c_str());

    Host host, second;
    EXPECT(!host.closed().empty() && !host.can_send_pixels());
    Json wrong = hub.info();
    wrong.set("key", "nope");
    EXPECT(host.connect("Test", wrong).code == "key");
    EXPECT(!host.connect("Test DCC", hub.info()) && host.closed().empty());
    EXPECT(second.connect("Another", hub.info()).code == "host_taken");

    int patches = 0;
    host.on_patch = [&](const Json& ops) { patches += static_cast<int>(ops.items().size()); };
    Json cam = camera("Kamera \xc3\xa9", 2.0, 40);
    EXPECT(!host.publish("shot.test", Json::object({{"z", cam}, {"a", camera("Other")}}), Json::object({{"fps", 24}, {"start", 1}, {"end", 48}})));
    EXPECT(host.stage()["name"].text() == "shot.test" && host.stage()["host"]["app"].text() == "Test DCC" && patches > 0);
    EXPECT(host.stage()["subjects"]["z"]["name"].text() == "Kamera \xc3\xa9" && host.stage()["subjects"]["z"]["channels"]["focal"]["value"].number() == 40);
    EXPECT(host.handle("z") && host.handle("z") < host.handle("a") && host.id(host.handle("a")) == "a" && !host.handle("nope"));

    EXPECT(!host.request("channel.set", Json::object({{"subject", "z"}, {"channel", "focal"}, {"value", 50.5}})).error);
    EXPECT(host.stage()["subjects"]["z"]["channels"]["focal"]["value"].number() == 50.5);
    EXPECT(host.request("rig.nonsense").error.code == "unknown");
    host.put("new", camera("New"));
    host.drop("a");
    EXPECT(!host.request("timeline.seek", Json::object({{"frame", 12}})).error);
    EXPECT(host.handle("new") && !host.handle("a") && host.frame_now() == 12);
    host.request("timeline.play");
    const double from = host.frame_now();
    const auto start = std::chrono::steady_clock::now();
    std::this_thread::sleep_for(std::chrono::milliseconds(250));
    host.poll();
    const double to = host.frame_now(), seconds = std::chrono::duration<double>(std::chrono::steady_clock::now() - start).count();
    EXPECT(std::fabs(to - from - seconds * 24) < 1.5);  // a busy machine sleeps longer

    // Calls to ourselves take the same way as calls from a phone.
    EXPECT(host.request("host.pick").error.code == "unknown");
    host.on_call = [](const std::string& method, const Json& p, const std::string&) -> Result {
        if (method != "host.pick") return {{}, {"unknown", "No such thing"}};
        return {Json::object({{"hit", true}, {"depth", p["u"].number() * 2}}), {}};
    };
    EXPECT(host.request("host.pick", Json::object({{"u", 0.75}})).value["depth"].number() == 1.5);
    EXPECT(host.request("host.other").error.message == "No such thing");
    const std::string big(3000000, '\x7f');
    EXPECT(host.can_send_pixels() && host.send_pixels(host.handle("z"), 1000, 750, big.data()) && !host.send_pixels(1, 0, 5, big.data()));
    for (int i = 0; i < 200 && !host.can_send_pixels(); ++i) std::this_thread::sleep_for(std::chrono::milliseconds(10));
    EXPECT(!host.request("hub.pairing").error && host.can_send_pixels());

    hub.stop();
    for (int i = 0; i < 200 && host.closed().empty(); ++i) std::this_thread::sleep_for(std::chrono::milliseconds(10));
    EXPECT(!host.closed().empty() && !hub.running() && host.request("hub.pairing").error.code == "closed");
}

#ifndef _WIN32
// A debugger does this too, and a DCC that waits for such a hub can never quit.
static void frozen(const std::string& binary) {
    HubOptions options;
    options.binary = binary;
    options.data_dir = (std::filesystem::temp_directory_path() / "motionstage-client-test-frozen").string();
    options.port = 0;
    options.extra = {"--no-discovery"};
    Hub hub;
    EXPECT(!hub.start(options));
    EXPECT(std::system(("pkill -STOP -P " + std::to_string(getpid()) + " motionstage").c_str()) == 0);
    std::thread([] {
        std::this_thread::sleep_for(std::chrono::seconds(10));
        std::printf("A frozen hub cannot be stopped\n");
        std::fflush(stdout);
        std::_Exit(1);
    }).detach();
    hub.stop();
    EXPECT(std::system(("pgrep -P " + std::to_string(getpid()) + " motionstage").c_str()) != 0);
}
#endif

int main() {
    json();
    space();
    const char* hub = std::getenv("MOTIONSTAGE_HUB");
    if (hub) session(hub);
#ifndef _WIN32
    if (hub) frozen(hub);
#endif
    std::printf(failures ? "%d failed\n" : hub ? "all good\n" : "all good, without a hub\n", failures);
    return failures > 0;
}
