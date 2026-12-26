// Just enough Arduino to run a sketch on this computer. The serial port is a file descriptor, given as the
// first argument, and pins to start with at HIGH follow it. Lines on stdin set pins, "A 0 512" and "D 2 1". Every new pulse goes to stdout, "9 1500".
#pragma once
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <thread>
#include <unistd.h>

using byte = unsigned char;
enum { LOW, HIGH, OUTPUT, INPUT_PULLUP, A0 = 0, A1, A2 };
#define constrain(v, lo, hi) ((v) < (lo) ? (lo) : (v) > (hi) ? (hi) : (v))

inline std::atomic<int> analog_pins[8], digital_pins[64];
inline int pulse[64], sent[64], raised = -1;

inline unsigned long millis() {
    static const auto start = std::chrono::steady_clock::now();
    return std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - start).count();
}
inline void pinMode(int, int) {}
inline int analogRead(int pin) { return analog_pins[pin]; }
inline int digitalRead(int pin) { return digital_pins[pin]; }
inline void digitalWrite(int pin, int on) {
    if (!on && pulse[pin] != sent[pin]) printf("%d %d\n", pin, sent[pin] = pulse[pin]), fflush(stdout);
    raised = on ? pin : -1;
}
inline void delayMicroseconds(unsigned us) {
    if (raised >= 0) pulse[raised] = us;
    std::this_thread::sleep_for(std::chrono::microseconds(us));
}
inline long map(long v, long a, long b, long c, long d) { return (v - a) * (d - c) / (b - a) + c; }

inline struct {
    int fd = -1, next = -1;
    void begin(long) {}
    int available() {
        unsigned char c;
        if (next < 0 && ::read(fd, &c, 1) == 1) next = c;
        return next >= 0;
    }
    int read() { int c = next; next = -1; return c; }
    void print(const std::string& s) { if (::write(fd, s.data(), s.size()) < 0) {} }
    void print(char c) { print(std::string(1, c)); }
    void print(int v) { print(std::to_string(v)); }
    void println(int v) { print(std::to_string(v) + "\r\n"); }
} Serial;

void setup();
void loop();

int main(int, char** args) {
    Serial.fd = atoi(args[1]);
    for (char** pin = args + 2; *pin; pin++) digital_pins[atoi(*pin)] = HIGH;
    std::thread([] {
        char kind;
        int pin, value;
        while (scanf(" %c %d %d", &kind, &pin, &value) == 3) (kind == 'A' ? analog_pins[pin] : digital_pins[pin]) = value;
        _exit(0);
    }).detach();
    setup();
    for (;;) loop(), usleep(500);
}
