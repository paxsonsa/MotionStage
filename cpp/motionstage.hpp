// MotionStage host client for C++17: what a DCC plugin needs to put its scene on stage.
// Copyright 2026 Andrew Paxson. SPDX-License-Identifier: Apache-2.0
//
// Put this file and motionstage.cpp in your plugin. They need nothing but the standard library, throw no
// exceptions and use no RTTI, so they build inside Unreal and the Houdini HDK as they are.
//
//     motionstage::Hub hub;
//     motionstage::Host host;
//     if (auto e = hub.start({"path/to/motionstage"})) return fail(e.message);
//     if (auto e = host.connect("Houdini 21", hub.info())) return fail(e.message);
//
// docs/dcc-guide.md explains what to do next and PROTOCOL.md what travels on the wire. Call everything
// in here from one thread. Callbacks only run inside `poll` and `request`, so nothing needs a lock.
#pragma once
#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

namespace motionstage {

// A JSON value. Reading something that is not there gives a null value, or the fallback you name.
class Json {
public:
    using Array = std::vector<Json>;
    using Object = std::vector<std::pair<std::string, Json>>;  // keeps its order: the first camera is camera A

    Json() = default;
    Json(std::nullptr_t) {}
    Json(const char* s) : kind_(Kind::text), text_(s ? s : "") {}
    Json(std::string_view s) : kind_(Kind::text), text_(s) {}
    Json(std::string s) : kind_(Kind::text), text_(std::move(s)) {}
    Json(Array a) : kind_(Kind::array), array_(std::move(a)) {}
    template <class T, class = std::enable_if_t<std::is_arithmetic_v<T>>>
    Json(T v) : kind_(std::is_same_v<T, bool> ? Kind::boolean : Kind::number), number_(static_cast<double>(v)) {}
    static Json object(Object members = {});

    bool is_null() const { return kind_ == Kind::null; }
    bool is_object() const { return kind_ == Kind::object; }
    bool is_array() const { return kind_ == Kind::array; }
    bool is_number() const { return kind_ == Kind::number; }
    bool is_text() const { return kind_ == Kind::text; }
    bool boolean(bool fallback = false) const { return kind_ == Kind::boolean ? number_ != 0 : fallback; }
    double number(double fallback = 0) const { return kind_ == Kind::number ? number_ : fallback; }
    std::string text(std::string_view fallback = "") const { return kind_ == Kind::text ? text_ : std::string(fallback); }
    const Array& items() const { return array_; }
    const Object& members() const { return members_; }

    const Json& operator[](std::string_view key) const;
    const Json& operator[](const char* key) const { return (*this)[std::string_view(key)]; }
    const Json& operator[](std::size_t i) const;
    const Json& operator[](int i) const { return (*this)[static_cast<std::size_t>(i)]; }
    // Changes or adds a member. A null value turns into an object first.
    Json& set(std::string_view key, Json value);
    void erase(std::string_view key);
    Json* find(std::string_view key);

    std::string dump() const;
    static bool parse(std::string_view from, Json& to);

private:
    enum class Kind : unsigned char { null, boolean, number, text, array, object };
    void write(std::string& out) const;

    Kind kind_ = Kind::null;
    double number_ = 0;
    std::string text_;
    Array array_;
    Object members_;
};

// `if (error)` is true when something went wrong.
struct Error {
    std::string code, message;
    explicit operator bool() const { return !code.empty(); }
};

struct Result {
    Json value;
    Error error;
};

// Where something is on the stage: metres, Y up, right handed, quaternion x y z w. Cameras look down -Z.
struct Pose {
    std::uint16_t handle = 0;
    std::uint32_t seq = 0;
    std::uint64_t t = 0;  // pass it on with the picture that shows this pose
    std::array<float, 3> position{0, 0, 0};
    std::array<float, 4> rotation{0, 0, 0, 1};
};

struct HubOptions {
    std::string binary;    // the hub program that ships with your plugin
    std::string name;      // stage name on the devices
    std::string data_dir;  // pairings live here, so keep it the same between runs
    std::string log = {};  // a file, or empty for none
    int port = -1;         // -1 lets the hub pick
    std::vector<std::string> extra = {};
};

// The hub, running as long as this object does. If your DCC crashes the hub notices, saves the running take and exits.
class Hub {
public:
    Hub();
    ~Hub();
    Hub(const Hub&) = delete;
    Hub& operator=(const Hub&) = delete;

    Error start(const HubOptions& options);
    void stop();
    bool running() const;
    const Json& info() const;  // `page` opens the hub page in a browser, `port` is the device port

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

struct PixelLayout {
    bool bgra = false;
    bool bottom_up = false;
};

class Host {
public:
    Host();
    ~Host();
    Host(const Host&) = delete;
    Host& operator=(const Host&) = delete;

    Error connect(const std::string& app, const Json& hub_info);
    void close();
    // Empty while connected, otherwise the reason.
    std::string closed() const;

    // `subjects` maps your own ids to `camera(...)` and the like. `can` lists the `host.*` calls you answer.
    Error publish(const std::string& scene, const Json& subjects, const Json& timeline = {}, const std::string& takes_dir = "",
                  const std::vector<std::string>& can = {});
    void put(const std::string& id, const Json& subject);
    void drop(const std::string& id);
    // The number of a subject in poses and pictures, or 0 if there is none.
    std::uint16_t handle(const std::string& id) const;
    // The other way round, or empty.
    std::string id(std::uint16_t handle) const;

    // Applies everything that arrived and runs your callbacks. Every 4 ms is good.
    std::size_t poll(std::size_t limit = 500);
    // The newest pose of every subject that moved since last time.
    std::vector<Pose> take_poses();
    // When somebody moved a subject in your DCC. `seq` goes up by itself.
    void send_pose(std::uint16_t handle, const std::array<float, 3>& position, const std::array<float, 4>& rotation);

    bool can_send_pixels() const;
    // Four bytes a pixel, no gaps between rows. Leave `pixels` alone until `can_send_pixels` is true again, or
    // until `close` returns.
    bool send_pixels(std::uint16_t handle, int width, int height, const void* pixels, std::uint64_t t = 0, PixelLayout layout = {});

    using Done = std::function<void(const Json& result, const Error& error)>;
    void call(const std::string& method, const Json& params, Done done);
    void notify(const std::string& method, const Json& params);
    // Calls and waits. Keeps polling, so your callbacks may run meanwhile.
    Result request(const std::string& method, const Json& params = {}, double timeout_seconds = 5);

    const Json& stage() const;  // the stage document
    std::int64_t hub_now() const;  // the hub clock, in microseconds
    double frame_now() const;  // the timeline frame, fractional while it runs

    std::function<void(const Json& ops)> on_patch;
    std::function<Result(const std::string& method, const Json& params, const std::string& client)> on_call;

private:
    struct Impl;
    std::unique_ptr<Impl> impl_;
};

// Something the app can put on a wheel.
Json channel(const std::string& label, double value, double low, double high, const std::string& unit = "");
// A camera with the channels every device knows. Add your own with `set`.
Json camera(const std::string& name, double aspect = 16.0 / 9, double focal = 35, double focus = 3, double fstop = 2.8, double sensor = 36);

// Between the stage and other worlds. `unit` is how many of your units make a metre. Houdini needs none of this.
void to_z_up(Pose& p, float unit = 1);  // Blender, 3ds Max, Maya in Z-up mode
void from_z_up(Pose& p, float unit = 1);
void to_unreal(Pose& p, float unit = 100);  // left handed, Z up, cameras look down +X
void from_unreal(Pose& p, float unit = 100);

}  // namespace motionstage
