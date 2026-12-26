// See motionstage.hpp. Copyright 2026 Andrew Paxson. SPDX-License-Identifier: Apache-2.0
#include "motionstage.hpp"

#include <atomic>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstdio>
#include <cstring>
#include <ctime>
#include <deque>
#include <locale>
#include <map>
#include <mutex>
#include <random>
#include <sstream>
#include <thread>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#include <winsock2.h>
#include <windows.h>
#include <ws2tcpip.h>
#else
#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/wait.h>
#include <unistd.h>
#ifdef __APPLE__
#include <crt_externs.h>
#else
extern char** environ;
#endif
#endif

namespace motionstage {

using std::size_t;
using std::string;
using std::string_view;

// -- JSON ------------------------------------------------------------------------------------------

namespace {

const Json& nothing() {
    static const Json none;
    return none;
}

// The C library writes and reads numbers the way the user's country does, which JSON does not.
double read_slowly(const string& s) {
    std::istringstream in(s);
    in.imbue(std::locale::classic());
    double v = 0;
    in >> v;
    return v;
}

struct Parser {
    const char* p;
    const char* end;
    int depth = 0;

    void space() {
        while (p < end && (*p == ' ' || *p == '\n' || *p == '\r' || *p == '\t')) ++p;
    }
    bool word(string_view w) {
        if (static_cast<size_t>(end - p) < w.size() || string_view(p, w.size()) != w) return false;
        p += w.size();
        return true;
    }
    bool hex(unsigned& out) {
        if (end - p < 4) return false;
        out = 0;
        for (int i = 0; i < 4; ++i) {
            char c = *p++;
            int d = c >= '0' && c <= '9' ? c - '0' : c >= 'a' && c <= 'f' ? c - 'a' + 10 : c >= 'A' && c <= 'F' ? c - 'A' + 10 : -1;
            if (d < 0) return false;
            out = out * 16 + static_cast<unsigned>(d);
        }
        return true;
    }
    static void utf8(string& out, unsigned c) {
        auto put = [&](unsigned b) { out += static_cast<char>(b); };
        if (c < 0x80) return put(c);
        if (c < 0x800) return put(0xC0 | c >> 6), put(0x80 | (c & 63));
        if (c < 0x10000) return put(0xE0 | c >> 12), put(0x80 | (c >> 6 & 63)), put(0x80 | (c & 63));
        put(0xF0 | c >> 18), put(0x80 | (c >> 12 & 63)), put(0x80 | (c >> 6 & 63)), put(0x80 | (c & 63));
    }
    bool text(string& out) {
        if (p >= end || *p != '"') return false;
        for (++p; p < end;) {
            const char* from = p;
            while (p < end && *p != '"' && *p != '\\') ++p;
            out.append(from, p);
            if (p >= end) return false;
            if (*p++ == '"') return true;
            if (p >= end) return false;
            char c = *p++;
            unsigned a, b;
            switch (c) {
                case 'n': out += '\n'; break;
                case 't': out += '\t'; break;
                case 'r': out += '\r'; break;
                case 'b': out += '\b'; break;
                case 'f': out += '\f'; break;
                case 'u':
                    if (!hex(a)) return false;
                    if (a >= 0xD800 && a < 0xDC00 && end - p >= 6 && p[0] == '\\' && p[1] == 'u') {
                        p += 2;
                        if (!hex(b)) return false;
                        a = 0x10000 + ((a - 0xD800) << 10) + (b - 0xDC00);
                    }
                    utf8(out, a);
                    break;
                default: out += c;
            }
        }
        return false;
    }
    bool number(double& out) {
        const char* from = p;
        bool minus = p < end && *p == '-';
        if (minus) ++p;
        std::uint64_t digits = 0;
        int count = 0, power = 0, seen = 0;
        auto run = [&](bool fraction) {
            for (; p < end && *p >= '0' && *p <= '9'; ++p, ++seen) {
                if (digits || *p != '0') ++count;
                if (count <= 18) digits = digits * 10 + static_cast<unsigned>(*p - '0');
                if (fraction) --power;
            }
        };
        run(false);
        if (p < end && *p == '.') ++p, run(true);
        if (!seen) return false;
        if (p < end && (*p == 'e' || *p == 'E')) {
            ++p;
            bool down = p < end && *p == '-';
            if (p < end && (*p == '-' || *p == '+')) ++p;
            int e = 0;
            const char* first = p;
            for (; p < end && *p >= '0' && *p <= '9'; ++p) e = e < 9999 ? e * 10 + (*p - '0') : e;
            if (p == first) return false;
            power += down ? -e : e;
        }
        static const double tens[] = {1e0,  1e1,  1e2,  1e3,  1e4,  1e5,  1e6,  1e7,  1e8,  1e9,  1e10, 1e11,
                                      1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22};
        if (count <= 15 && power >= -22 && power <= 22) {  // both sides are exact, so the result is the nearest there is
            double v = static_cast<double>(digits);
            v = power < 0 ? v / tens[-power] : v * tens[power];
            out = minus ? -v : v;
        } else {
            out = read_slowly(string(from, p));
        }
        return true;
    }
    bool value(Json& out) {
        space();
        if (p >= end || depth > 100) return false;
        if (*p == '"') {
            string s;
            if (!text(s)) return false;
            out = Json(std::move(s));
            return true;
        }
        if (*p == '{') {
            ++p, ++depth;
            Json::Object all;
            for (space(); p < end && *p != '}'; space()) {
                if (!all.empty()) {
                    if (*p++ != ',') return false;
                    space();
                }
                all.emplace_back();
                if (!text(all.back().first)) return false;
                space();
                if (p >= end || *p++ != ':' || !value(all.back().second)) return false;
            }
            if (p >= end) return false;
            ++p, --depth;
            out = Json::object(std::move(all));
            return true;
        }
        if (*p == '[') {
            ++p, ++depth;
            Json::Array all;
            for (space(); p < end && *p != ']'; space()) {
                if (!all.empty() && *p++ != ',') return false;
                all.emplace_back();
                if (!value(all.back())) return false;
            }
            if (p >= end) return false;
            ++p, --depth;
            out = Json(std::move(all));
            return true;
        }
        if (word("true")) return out = Json(true), true;
        if (word("false")) return out = Json(false), true;
        if (word("null")) return out = Json(), true;
        double v;
        if (!number(v)) return false;
        out = Json(v);
        return true;
    }
};

void write_text(string& out, const string& s) {
    out += '"';
    for (char c : s) {
        if (c == '"' || c == '\\') {
            out += '\\';
            out += c;
        } else if (static_cast<unsigned char>(c) < 0x20) {
            char b[8];
            std::snprintf(b, sizeof b, "\\u%04x", c);
            out += b;
        } else {
            out += c;
        }
    }
    out += '"';
}

void write_number(string& out, double v) {
    char b[40];
    if (!std::isfinite(v)) {
        out += "null";
        return;
    }
    if (v == std::floor(v) && std::fabs(v) < 1e15) {
        std::snprintf(b, sizeof b, "%lld", static_cast<long long>(v));
        out += b;
        return;
    }
    for (int digits : {15, 17}) {
        std::snprintf(b, sizeof b, "%.*g", digits, v);
        for (char* c = b; *c; ++c)
            if (!std::strchr("0123456789+-eE", *c)) *c = '.';
        double back = 0;
        Parser again{b, b + std::strlen(b)};
        if (again.number(back) && back == v) break;
    }
    out += b;
}

}  // namespace

Json Json::object(Object members) {
    Json j;
    j.kind_ = Kind::object;
    j.members_ = std::move(members);
    return j;
}

const Json& Json::operator[](string_view key) const {
    for (const auto& m : members_)
        if (m.first == key) return m.second;
    return nothing();
}

const Json& Json::operator[](size_t i) const { return i < array_.size() ? array_[i] : nothing(); }

Json* Json::find(string_view key) {
    for (auto& m : members_)
        if (m.first == key) return &m.second;
    return nullptr;
}

Json& Json::set(string_view key, Json value) {
    if (kind_ != Kind::object) *this = object();
    if (Json* j = find(key)) {
        *j = std::move(value);
    } else {
        members_.emplace_back(string(key), std::move(value));
    }
    return *this;
}

void Json::erase(string_view key) {
    for (auto m = members_.begin(); m != members_.end(); ++m)
        if (m->first == key) {
            members_.erase(m);
            return;
        }
}

void Json::write(string& out) const {
    switch (kind_) {
        case Kind::null: out += "null"; break;
        case Kind::boolean: out += number_ != 0 ? "true" : "false"; break;
        case Kind::number: write_number(out, number_); break;
        case Kind::text: write_text(out, text_); break;
        case Kind::array:
            out += '[';
            for (size_t i = 0; i < array_.size(); ++i) {
                if (i) out += ',';
                array_[i].write(out);
            }
            out += ']';
            break;
        case Kind::object:
            out += '{';
            for (size_t i = 0; i < members_.size(); ++i) {
                if (i) out += ',';
                write_text(out, members_[i].first);
                out += ':';
                members_[i].second.write(out);
            }
            out += '}';
    }
}

string Json::dump() const {
    string out;
    write(out);
    return out;
}

bool Json::parse(string_view from, Json& to) {
    Parser parser{from.data(), from.data() + from.size()};
    if (!parser.value(to)) return false;
    parser.space();
    return parser.p == parser.end;
}

// -- the hub process -------------------------------------------------------------------------------

namespace {

using Clock = std::chrono::steady_clock;

std::int64_t now_us() {
    return std::chrono::duration_cast<std::chrono::microseconds>(Clock::now().time_since_epoch()).count();
}

std::vector<string> hub_arguments(const HubOptions& o, long utc_offset) {
    std::vector<string> a{o.binary, "--child", "--utc-offset", std::to_string(utc_offset)};
    auto add = [&](const char* flag, const string& v) {
        if (!v.empty()) a.insert(a.end(), {flag, v});
    };
    add("--name", o.name);
    add("--data-dir", o.data_dir);
    if (o.port >= 0) add("--port", std::to_string(o.port));
    a.insert(a.end(), o.extra.begin(), o.extra.end());
    return a;
}

constexpr auto kStartTime = std::chrono::seconds(8);

}  // namespace

#ifdef _WIN32

namespace {

std::wstring wide(const string& s) {
    int n = MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), nullptr, 0);
    std::wstring w(static_cast<size_t>(n), L'\0');
    MultiByteToWideChar(CP_UTF8, 0, s.data(), static_cast<int>(s.size()), &w[0], n);
    return w;
}

// The rules every Windows program uses to take its command line apart again.
std::wstring quoted(const string& s) {
    std::wstring out = L"\"";
    size_t slashes = 0;
    for (wchar_t c : wide(s)) {
        if (c == L'\\') {
            ++slashes;
            continue;
        }
        out.append(c == L'"' ? slashes * 2 + 1 : slashes, L'\\');
        slashes = 0;
        out += c;
    }
    out.append(slashes * 2, L'\\');
    return out + L'"';
}

long utc_offset() {
    TIME_ZONE_INFORMATION z{};
    DWORD kind = GetTimeZoneInformation(&z);
    LONG bias = z.Bias + (kind == TIME_ZONE_ID_DAYLIGHT ? z.DaylightBias : kind == TIME_ZONE_ID_STANDARD ? z.StandardBias : 0);
    return -bias * 60;
}

}  // namespace

struct Hub::Impl {
    Json info;
    HANDLE process = nullptr, to = nullptr, from = nullptr;

    bool running() const { return process && WaitForSingleObject(process, 0) == WAIT_TIMEOUT; }

    Error start(const HubOptions& o) {
        SECURITY_ATTRIBUTES inherit{sizeof inherit, nullptr, TRUE};
        HANDLE child_in = nullptr, child_out = nullptr;
        if (!CreatePipe(&child_in, &to, &inherit, 0) || !CreatePipe(&from, &child_out, &inherit, 0)) return {"start", "No pipe to the hub"};
        SetHandleInformation(to, HANDLE_FLAG_INHERIT, 0);
        SetHandleInformation(from, HANDLE_FLAG_INHERIT, 0);
        HANDLE log = CreateFileW(o.log.empty() ? L"NUL" : wide(o.log).c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit,
                                 o.log.empty() ? OPEN_EXISTING : CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);

        // Hand over these three and nothing else that happens to be open in the DCC.
        std::vector<HANDLE> give{child_in, child_out};
        if (log != INVALID_HANDLE_VALUE) give.push_back(log);
        SIZE_T size = 0;
        InitializeProcThreadAttributeList(nullptr, 1, 0, &size);
        std::vector<char> room(size);
        auto* list = reinterpret_cast<LPPROC_THREAD_ATTRIBUTE_LIST>(room.data());
        InitializeProcThreadAttributeList(list, 1, 0, &size);
        UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, give.data(), give.size() * sizeof(HANDLE), nullptr, nullptr);

        STARTUPINFOEXW si{};
        si.StartupInfo.cb = sizeof si;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = child_in;
        si.StartupInfo.hStdOutput = child_out;
        si.StartupInfo.hStdError = log == INVALID_HANDLE_VALUE ? nullptr : log;
        si.lpAttributeList = list;
        std::wstring line;
        for (const string& a : hub_arguments(o, utc_offset())) line += (line.empty() ? L"" : L" ") + quoted(a);
        PROCESS_INFORMATION pi{};
        BOOL ok = CreateProcessW(wide(o.binary).c_str(), &line[0], nullptr, nullptr, TRUE, CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT, nullptr,
                                 nullptr, &si.StartupInfo, &pi);
        DeleteProcThreadAttributeList(list);
        CloseHandle(child_in);
        CloseHandle(child_out);
        if (log != INVALID_HANDLE_VALUE) CloseHandle(log);
        if (!ok) return {"start", "There is no hub that runs at " + o.binary};
        CloseHandle(pi.hThread);
        process = pi.hProcess;
        return {};
    }

    // One more piece of its output. False when there will be none.
    bool read(string& line) {
        DWORD ready = 0, n = 0;
        if (!PeekNamedPipe(from, nullptr, 0, nullptr, &ready, nullptr)) return false;
        if (!ready) {
            Sleep(5);
            return true;
        }
        char b[512];
        if (!ReadFile(from, b, sizeof b, &n, nullptr) || !n) return false;
        line.append(b, n);
        return true;
    }

    void stop() {
        if (to) CloseHandle(to);
        if (process) {
            if (WaitForSingleObject(process, 3000) == WAIT_TIMEOUT) TerminateProcess(process, 1);
            CloseHandle(process);
        }
        if (from) CloseHandle(from);
        process = to = from = nullptr;
    }
};

#else

namespace {

long utc_offset() {
    std::time_t t = std::time(nullptr);
    std::tm local{};
    localtime_r(&t, &local);
    return local.tm_gmtoff;
}

// Out of the way of 0, 1 and 2, and closed in every program the DCC starts. A copy of our end
// somewhere else would keep the hub alive after a crash.
int keep_private(int fd) {
    int moved = fcntl(fd, F_DUPFD_CLOEXEC, 3);
    ::close(fd);
    return moved;
}

bool open_pipe(int (&ends)[2]) {
    if (pipe(ends)) return false;
    ends[0] = keep_private(ends[0]);
    ends[1] = keep_private(ends[1]);
    return ends[0] >= 0 && ends[1] >= 0;
}

}  // namespace

struct Hub::Impl {
    Json info;
    pid_t process = 0;
    int to = -1, from = -1;

    bool running() const {
        if (process <= 0) return false;
        siginfo_t s{};
        return waitid(P_PID, static_cast<id_t>(process), &s, WEXITED | WNOHANG | WNOWAIT) == 0 && s.si_pid == 0;
    }

    Error start(const HubOptions& o) {
        struct stat st {};
        if (stat(o.binary.c_str(), &st) == 0 && access(o.binary.c_str(), X_OK) != 0) chmod(o.binary.c_str(), st.st_mode | S_IXUSR);  // zip files lose it
        int in[2] = {-1, -1}, out[2] = {-1, -1};
        if (!open_pipe(in) || !open_pipe(out)) return {"start", "No pipe to the hub"};
        to = in[1];
        from = out[0];
        posix_spawn_file_actions_t files;
        posix_spawn_file_actions_init(&files);
        posix_spawn_file_actions_adddup2(&files, in[0], 0);
        posix_spawn_file_actions_adddup2(&files, out[1], 1);
        posix_spawn_file_actions_addopen(&files, 2, o.log.empty() ? "/dev/null" : o.log.c_str(), O_WRONLY | O_CREAT | O_TRUNC, 0644);
        std::vector<string> args = hub_arguments(o, utc_offset());
        std::vector<char*> argv;
        for (string& a : args) argv.push_back(&a[0]);
        argv.push_back(nullptr);
#ifdef __APPLE__
        char** env = *_NSGetEnviron();
#else
        char** env = environ;
#endif
        int failed = posix_spawn(&process, o.binary.c_str(), &files, nullptr, argv.data(), env);
        posix_spawn_file_actions_destroy(&files);
        ::close(in[0]);
        ::close(out[1]);
        if (failed) {
            process = 0;
            return {"start", "There is no hub that runs at " + o.binary + ": " + std::strerror(failed)};
        }
        return {};
    }

    bool read(string& line) {
        pollfd f{from, POLLIN, 0};
        if (::poll(&f, 1, 50) <= 0) return true;
        char b[512];
        ssize_t n = ::read(from, b, sizeof b);
        if (n <= 0) return false;
        line.append(b, static_cast<size_t>(n));
        return true;
    }

    void stop() {
        if (to >= 0) ::close(to);
        if (process > 0) {
            for (int i = 0; i < 300 && running(); ++i) std::this_thread::sleep_for(std::chrono::milliseconds(10));
            kill(process, SIGKILL);  // also when it is frozen, which running() takes for gone. Nobody else has its id before waitpid
            while (waitpid(process, nullptr, 0) < 0 && errno == EINTR) {}
        }
        if (from >= 0) ::close(from);
        process = 0;
        to = from = -1;
    }
};

#endif

Hub::Hub() : impl_(new Impl) {}
Hub::~Hub() { stop(); }
bool Hub::running() const { return impl_->running(); }
const Json& Hub::info() const { return impl_->info; }

void Hub::stop() {
    impl_->stop();
    impl_->info = Json();
}

Error Hub::start(const HubOptions& options) {
    stop();
    Error e = impl_->start(options);
    string line;
    auto end = Clock::now() + kStartTime;
    while (!e && line.find('\n') == string::npos)
        if (!impl_->read(line) || Clock::now() > end) break;
    if (!e && !(Json::parse(line, impl_->info) && impl_->info["ready"].boolean()))
        e = {"start", "The MotionStage hub did not start" + (options.log.empty() ? ". Name a file in `log` to see why" : ", see " + options.log)};
    if (e) stop();
    return e;
}

// -- the connection --------------------------------------------------------------------------------

namespace {

#ifdef _WIN32
using Socket = SOCKET;
using Bytes = int;
const Socket kNoSocket = INVALID_SOCKET;
void hang_up(Socket s) { shutdown(s, SD_BOTH); }
void close_socket(Socket s) { closesocket(s); }
void allow_silence(Socket s, int seconds) {
    DWORD ms = static_cast<DWORD>(seconds) * 1000;
    for (int which : {SO_RCVTIMEO, SO_SNDTIMEO}) setsockopt(s, SOL_SOCKET, which, reinterpret_cast<const char*>(&ms), sizeof ms);
}
void start_sockets() {
    static const int once = [] {
        WSADATA d;
        return WSAStartup(MAKEWORD(2, 2), &d);
    }();
    (void)once;
}
#else
using Socket = int;
using Bytes = size_t;
const Socket kNoSocket = -1;
void hang_up(Socket s) { shutdown(s, SHUT_RDWR); }
void close_socket(Socket s) { ::close(s); }
void allow_silence(Socket s, int seconds) {
    timeval t{};
    t.tv_sec = seconds;
    for (int which : {SO_RCVTIMEO, SO_SNDTIMEO}) setsockopt(s, SOL_SOCKET, which, &t, sizeof t);
}
void start_sockets() {}
#endif

bool interrupted() {
#ifdef _WIN32
    return false;
#else
    return errno == EINTR;
#endif
}

bool send_all(Socket s, const void* data, size_t size) {
#ifdef MSG_NOSIGNAL
    const int flags = MSG_NOSIGNAL;
#else
    const int flags = 0;
#endif
    auto* p = static_cast<const char*>(data);
    while (size) {
        const size_t chunk = size < (1u << 30) ? size : (1u << 30);
        const auto n = ::send(s, p, static_cast<Bytes>(chunk), flags);
        if (n < 0 && interrupted()) continue;
        if (n <= 0) return false;
        p += n;
        size -= static_cast<size_t>(n);
    }
    return true;
}

bool read_all(Socket s, char* p, size_t size) {
    while (size) {
        const size_t chunk = size < (1u << 30) ? size : (1u << 30);
        const auto n = ::recv(s, p, static_cast<Bytes>(chunk), 0);
        if (n < 0 && interrupted()) continue;
        if (n <= 0) return false;
        p += n;
        size -= static_cast<size_t>(n);
    }
    return true;
}

enum : std::uint8_t { kJson = 1, kPose = 2, kPixels = 4 };
constexpr size_t kPoseSize = 44, kPixelsHead = 16, kLargest = 1u << 28;

template <class T>
void put_int(string& out, T v) {
    for (int shift = static_cast<int>(sizeof(T)) * 8 - 8; shift >= 0; shift -= 8)
        out += static_cast<char>(static_cast<std::uint64_t>(v) >> shift & 255);
}

void put_float(string& out, float f) {
    std::uint32_t bits;
    std::memcpy(&bits, &f, 4);
    put_int(out, bits);
}

template <class T>
T get(const char*& p) {
    std::uint64_t v = 0;
    for (size_t i = 0; i < sizeof(T); ++i) v = v << 8 | static_cast<unsigned char>(*p++);
    return static_cast<T>(v);
}

float get_float(const char*& p) {
    const auto bits = get<std::uint32_t>(p);
    float f;
    std::memcpy(&f, &bits, 4);
    return f;
}

void put_frame(string& out, std::uint8_t kind, string_view body) {
    put_int(out, static_cast<std::uint32_t>(body.size() + 1));
    put_int(out, kind);
    out += body;
}

bool read_frame(Socket s, std::uint8_t& kind, string& body) {
    char head[5];
    if (!read_all(s, head, 5)) return false;
    const char* p = head;
    const auto size = get<std::uint32_t>(p);
    kind = static_cast<std::uint8_t>(*p);
    if (size < 1 || size > kLargest) return false;
    body.resize(size - 1);
    return read_all(s, &body[0], body.size());
}

void apply(Json& stage, const Json& ops) {
    for (const Json& op : ops.items()) {
        const Json::Array& path = op[0].items();
        if (path.empty()) continue;
        Json* at = &stage;
        for (size_t i = 0; at && i + 1 < path.size(); ++i) at = at->find(path[i].text());
        if (!at) continue;
        if (op.items().size() > 1) {
            at->set(path.back().text(), op[1]);
        } else {
            at->erase(path.back().text());
        }
    }
}

}  // namespace

struct Host::Impl {
    string app;
    Json stage;
    std::map<std::uint32_t, Done> replies;
    std::uint32_t next_call = 1, next_pose = 1;

    Socket socket = kNoSocket;
    std::thread reader, writer;
    std::atomic<std::int64_t> offset{0};

    // Everything below is shared with the two threads.
    mutable std::mutex mutex;
    std::condition_variable wake;
    string why = "Not connected";
    std::deque<Json> in;
    std::map<std::uint16_t, Pose> poses;
    string out;
    string pixels_head;
    const void* pixels = nullptr;
    size_t pixels_size = 0;
    bool sending = false;

    void queue(std::uint8_t kind, string_view body) {
        std::lock_guard<std::mutex> hold(mutex);
        if (!why.empty()) return;
        put_frame(out, kind, body);
        wake.notify_one();
    }

    void shut(const string& reason) {
        std::lock_guard<std::mutex> hold(mutex);
        if (!why.empty()) return;
        why = reason;
        hang_up(socket);
        wake.notify_one();
    }

    void close() {
        shut("closed");
        if (reader.joinable()) reader.join();
        if (writer.joinable()) writer.join();
        if (socket != kNoSocket) close_socket(socket);
        socket = kNoSocket;
        pixels = nullptr;
        out.clear();
        in.clear();
        poses.clear();
        replies.clear();
    }

    void write_loop() {
        auto last_ping = Clock::now() - std::chrono::hours(1);
        string text, head;
        for (;;) {
            const void* picture = nullptr;
            size_t size = 0;
            {
                std::unique_lock<std::mutex> hold(mutex);
                wake.wait_for(hold, std::chrono::milliseconds(500), [&] { return !why.empty() || !out.empty() || pixels; });
                if (!why.empty()) return;
                text.clear();
                text.swap(out);
                if (pixels) {
                    head.swap(pixels_head);
                    picture = pixels;
                    size = pixels_size;
                    pixels = nullptr;
                    sending = true;
                }
            }
            bool ok = send_all(socket, text.data(), text.size());
            if (ok && picture) ok = send_all(socket, head.data(), head.size()) && send_all(socket, picture, size);
            {
                std::lock_guard<std::mutex> hold(mutex);
                sending = false;
            }
            if (!ok) return shut("The hub stopped listening");
            if (Clock::now() - last_ping > std::chrono::seconds(1)) {
                last_ping = Clock::now();
                queue(kJson, Json::object({{"t", "ping"}, {"at", now_us()}}).dump());
            }
        }
    }

    void read_loop() {
        std::uint8_t kind;
        string body;
        double best = -1;
        while (read_frame(socket, kind, body)) {
            if (kind == kPose && body.size() >= kPoseSize) {
                const char* p = body.data();
                Pose v;
                v.handle = get<std::uint16_t>(p);
                p += 2;  // flags
                v.seq = get<std::uint32_t>(p);
                v.t = get<std::uint64_t>(p);
                for (float& f : v.position) f = get_float(p);
                for (float& f : v.rotation) f = get_float(p);
                std::lock_guard<std::mutex> hold(mutex);
                poses[v.handle] = v;
            } else if (kind == kJson) {
                Json m;
                if (!Json::parse(body, m)) return shut("The hub said something that is not JSON");
                if (m["t"].text() == "pong") {
                    // Trust quick round trips. Let old records age so a drifting clock is followed.
                    const double now = static_cast<double>(now_us()), at = m["at"].number(), trip = now - at;
                    if (best < 0 || trip <= best * 1.2 + 50) {
                        offset = static_cast<std::int64_t>(m["now"].number() - (at + now) / 2);
                        best = trip;
                    } else {
                        best *= 1.05;
                    }
                } else {
                    std::lock_guard<std::mutex> hold(mutex);
                    in.push_back(std::move(m));
                }
            }
        }
        shut("The hub closed the connection");
    }
};

Host::Host() : impl_(new Impl) {}
Host::~Host() { impl_->close(); }
void Host::close() { impl_->close(); }
const Json& Host::stage() const { return impl_->stage; }

Error Host::connect(const string& app, const Json& hub_info) {
    Impl& m = *impl_;
    m.close();
    start_sockets();
    m.app = app;
    const Error silent{"closed", "The hub did not answer"};
    m.socket = ::socket(AF_INET, SOCK_STREAM, 0);
    if (m.socket == kNoSocket) return silent;
#ifndef _WIN32
    fcntl(m.socket, F_SETFD, FD_CLOEXEC);
#endif
    const int yes = 1;
    setsockopt(m.socket, IPPROTO_TCP, TCP_NODELAY, reinterpret_cast<const char*>(&yes), sizeof yes);
#ifdef SO_NOSIGPIPE
    setsockopt(m.socket, SOL_SOCKET, SO_NOSIGPIPE, &yes, sizeof yes);
#endif
    allow_silence(m.socket, 5);
    sockaddr_in to{};
    to.sin_family = AF_INET;
    to.sin_port = htons(static_cast<std::uint16_t>(hub_info["host_port"].number()));
    to.sin_addr.s_addr = htonl(INADDR_LOOPBACK);

    std::random_device dice;
    char id[24];
    std::snprintf(id, sizeof id, "host-%08x%04x", dice(), dice() & 0xFFFF);
    string hello, body;
    put_frame(hello, kJson, Json::object({{"t", "hello"}, {"msp", 3}, {"role", "host"}, {"id", id}, {"name", app}, {"app", app},
                                          {"key", hub_info["key"]}}).dump());
    std::uint8_t kind = 0;
    Json answer;
    if (::connect(m.socket, reinterpret_cast<const sockaddr*>(&to), sizeof to) != 0 || !send_all(m.socket, hello.data(), hello.size()) ||
        !read_frame(m.socket, kind, body) || !Json::parse(body, answer) || answer["t"].text() != "welcome") {
        close_socket(m.socket);
        m.socket = kNoSocket;
        if (answer["t"].text() == "denied") return {answer["code"].text("closed"), answer["message"].text()};
        return silent;
    }
    m.stage = answer["stage"];
    m.offset = static_cast<std::int64_t>(answer["now"].number()) - now_us();
    allow_silence(m.socket, 12);
    m.why.clear();
    m.reader = std::thread([&m] { m.read_loop(); });
    m.writer = std::thread([&m] { m.write_loop(); });
    return {};
}

string Host::closed() const {
    std::lock_guard<std::mutex> hold(impl_->mutex);
    return impl_->why;
}

Error Host::publish(const string& scene, const Json& subjects, const Json& timeline, const string& takes_dir, const std::vector<string>& can) {
    Json::Array able(can.begin(), can.end());
    return request("stage.publish", Json::object({{"name", scene}, {"app", impl_->app}, {"subjects", subjects},
                                                  {"can", std::move(able)}, {"timeline", timeline.is_object() ? timeline : Json::object()},
                                                  {"takes_dir", takes_dir.empty() ? Json() : Json(takes_dir)}})).error;
}

void Host::put(const string& id, const Json& subject) { notify("subject.put", Json::object({{"id", id}, {"subject", subject}})); }
void Host::drop(const string& id) { notify("subject.drop", Json::object({{"id", id}})); }

std::uint16_t Host::handle(const string& id) const {
    return static_cast<std::uint16_t>(impl_->stage["subjects"][id]["handle"].number());
}

string Host::id(std::uint16_t handle) const {
    for (const auto& s : impl_->stage["subjects"].members())
        if (s.second["handle"].number() == handle) return s.first;
    return {};
}

size_t Host::poll(size_t limit) {
    Impl& m = *impl_;
    size_t n = 0;
    for (; n < limit; ++n) {
        Json msg;
        {
            std::lock_guard<std::mutex> hold(m.mutex);
            if (m.in.empty()) break;
            msg = std::move(m.in.front());
            m.in.pop_front();
        }
        const string t = msg["t"].text();
        if (t == "patch") {
            apply(m.stage, msg["ops"]);
            if (on_patch) on_patch(msg["ops"]);
        } else if (t == "ret") {
            auto found = m.replies.find(static_cast<std::uint32_t>(msg["id"].number()));
            if (found == m.replies.end()) continue;
            Done done = std::move(found->second);
            m.replies.erase(found);
            done(msg["r"], msg["ok"].boolean() ? Error{} : Error{msg["code"].text("failed"), msg["message"].text()});
        } else if (t == "call") {
            Result r{{}, {"unknown", "This host answers no calls"}};
            if (on_call) r = on_call(msg["m"].text(), msg["p"], msg["from"].text());
            if (msg["id"].is_null()) continue;
            Json back = Json::object({{"t", "ret"}, {"id", msg["id"]}, {"ok", !r.error}});
            if (r.error) {
                back.set("code", r.error.code).set("message", r.error.message);
            } else {
                back.set("r", r.value.is_null() ? Json::object() : r.value);
            }
            m.queue(kJson, back.dump());
        }
    }
    return n;
}

std::vector<Pose> Host::take_poses() {
    std::map<std::uint16_t, Pose> fresh;
    {
        std::lock_guard<std::mutex> hold(impl_->mutex);
        fresh.swap(impl_->poses);
    }
    std::vector<Pose> all;
    for (const auto& p : fresh) all.push_back(p.second);
    return all;
}

void Host::send_pose(std::uint16_t handle, const std::array<float, 3>& position, const std::array<float, 4>& rotation) {
    string b;
    put_int(b, handle);
    put_int(b, std::uint16_t{0});
    put_int(b, impl_->next_pose++);
    put_int(b, std::uint64_t{0});
    for (float f : position) put_float(b, f);
    for (float f : rotation) put_float(b, f);
    impl_->queue(kPose, b);
}

bool Host::can_send_pixels() const {
    std::lock_guard<std::mutex> hold(impl_->mutex);
    return impl_->why.empty() && !impl_->pixels && !impl_->sending;
}

bool Host::send_pixels(std::uint16_t handle, int width, int height, const void* pixels, std::uint64_t t, PixelLayout layout) {
    if (!pixels || width < 1 || height < 1 || width > 0xFFFF || height > 0xFFFF || !can_send_pixels()) return false;
    Impl& m = *impl_;
    std::lock_guard<std::mutex> hold(m.mutex);
    m.pixels_size = static_cast<size_t>(width) * static_cast<size_t>(height) * 4;
    m.pixels_head.clear();
    put_int(m.pixels_head, static_cast<std::uint32_t>(1 + kPixelsHead + m.pixels_size));
    put_int(m.pixels_head, std::uint8_t{kPixels});
    put_int(m.pixels_head, handle);
    put_int(m.pixels_head, static_cast<std::uint8_t>(layout.bgra));
    put_int(m.pixels_head, static_cast<std::uint8_t>(layout.bottom_up));
    put_int(m.pixels_head, static_cast<std::uint16_t>(width));
    put_int(m.pixels_head, static_cast<std::uint16_t>(height));
    put_int(m.pixels_head, t);
    m.pixels = pixels;
    m.wake.notify_one();
    return true;
}

void Host::call(const string& method, const Json& params, Done done) {
    const std::uint32_t n = impl_->next_call++;
    if (done) impl_->replies[n] = std::move(done);
    impl_->queue(kJson, Json::object({{"t", "call"}, {"id", n}, {"m", method}, {"p", params.is_null() ? Json::object() : params}}).dump());
}

void Host::notify(const string& method, const Json& params) {
    impl_->queue(kJson, Json::object({{"t", "call"}, {"m", method}, {"p", params.is_null() ? Json::object() : params}}).dump());
}

Result Host::request(const string& method, const Json& params, double timeout_seconds) {
    // Shared, because the answer may come long after we gave up on it.
    struct Box {
        bool full = false;
        Result result;
    };
    auto box = std::make_shared<Box>();
    call(method, params, [box](const Json& r, const Error& e) {
        box->full = true;
        box->result = {r, e};
    });
    const auto end = Clock::now() + std::chrono::duration<double>(timeout_seconds);
    while (!box->full) {
        if (poll()) continue;
        const string gone = closed();
        if (!gone.empty()) return {{}, {"closed", gone}};
        if (Clock::now() > end) return {{}, {"timeout", method + " did not answer"}};
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    return box->result;
}

std::int64_t Host::hub_now() const { return now_us() + impl_->offset; }

double Host::frame_now() const {
    const Json& t = impl_->stage["timeline"];
    const double run = static_cast<double>(hub_now()) - t["at"].number();
    return t["frame"].number() + (t["state"].text() == "stopped" || run < 0 ? 0 : run / 1e6 * t["fps"].number());
}

// -- describing a scene ----------------------------------------------------------------------------

Json channel(const string& label, double value, double low, double high, const string& unit) {
    return Json::object({{"label", label}, {"value", value}, {"min", low}, {"max", high}, {"unit", unit}});
}

Json camera(const string& name, double aspect, double focal, double focus, double fstop, double sensor) {
    return Json::object({{"name", name},
                         {"kind", "camera"},
                         {"aspect", aspect},
                         {"channels", Json::object({{"focal", channel("Focal length", focal, 8, 300, "mm")},
                                                    {"focus", channel("Focus", focus, 0.1, 1000, "m")},
                                                    {"fstop", channel("Aperture", fstop, 0.7, 32, "f")},
                                                    {"sensor", channel("Sensor width", sensor, 1, 100, "mm")}})}});
}

// A quarter turn about X takes one to the other. Both kinds of camera look down their own -Z.
void to_z_up(Pose& p, float unit) {
    const auto [x, y, z] = p.position;
    const auto [a, b, c, w] = p.rotation;
    const float s = 0.70710678f;
    p.position = {x * unit, -z * unit, y * unit};
    p.rotation = {s * (a + w), s * (b - c), s * (c + b), s * (w - a)};
}

void from_z_up(Pose& p, float unit) {
    const auto [x, y, z] = p.position;
    const auto [a, b, c, w] = p.rotation;
    const float s = 0.70710678f;
    p.position = {x / unit, z / unit, -y / unit};
    p.rotation = {s * (a - w), s * (b + c), s * (c - b), s * (w + a)};
}

// Forward is -Z here and +X there, right is X here and Y there, up is Y here and Z there. That mirrors
// the world, so the axis of a rotation flips as well.
void to_unreal(Pose& p, float unit) {
    const auto [x, y, z] = p.position;
    const auto [a, b, c, w] = p.rotation;
    p.position = {-z * unit, x * unit, y * unit};
    p.rotation = {c, -a, -b, w};
}

void from_unreal(Pose& p, float unit) {
    const auto [x, y, z] = p.position;
    const auto [a, b, c, w] = p.rotation;
    p.position = {y / unit, z / unit, -x / unit};
    p.rotation = {-b, -c, a, w};
}

}  // namespace motionstage
