// A small motion base with three servos and two knobs, for examples/hardware/bridge.py.
//
// It needs a board with USB serial and no library. It compiles for an Uno and a Nano ESP32. On another board,
// check the pins below first.
//
// From the computer:  M <pitch> <roll> <heave>   each -1000 to 1000, how far of its travel
// To the computer:    K <knob> <0 to 1000>       when somebody turns one, and once a second
//                     E <0 or 1>                 the stop switch, once a second
//
// This is the last thing before the motors, so the limits that matter are here. Once it runs, it never moves
// faster than STEP. When the computer goes quiet it returns to the middle, and when the stop switch opens it
// stays where it is. After either it eases in slowly.
//
// The one jump it cannot avoid is the first. A servo does not say where it is, so it goes to the middle at full
// speed when the board starts. If the stop switch is open then, that waits until somebody closes it.
//
// That is enough for a model on your desk. If a person sits on it, the stop switch has to cut the power
// to the motors by itself, without this code.

const int SERVOS[] = {9, 10, 11};       // pitch, roll, heave
const int MIDDLE[] = {1500, 1500, 1500};  // pulse in microseconds when the platform is level
const int TRAVEL[] = {300, 300, 300};     // pulse change at the end of the travel. Negative turns it around
const int KNOBS[] = {A0, A1};
#ifdef ARDUINO_ARCH_ESP32
const int KNOB_MAX = 4095;
#else
const int KNOB_MAX = 1023;
#endif
const int NOISE = KNOB_MAX / 255;      // the last digits of a knob are never still
const int STOP = 2;                     // to ground through a normally closed switch, so a cut wire stops it too

const int STEP = 15;                    // of 1000, every 20 ms. End to end takes 2.7 seconds
const int HOME_STEP = 4;                // the slow way, back to the middle or into a move
const unsigned long QUIET = 250;        // milliseconds without a word from the computer

const int AXES = sizeof SERVOS / sizeof *SERVOS;
const int DIALS = sizeof KNOBS / sizeof *KNOBS;

int target[AXES], at[AXES], dial[DIALS];
unsigned long heard = 0, frame = 0, told = 0;
bool armed = false;
bool settled[AXES];  // false while an axis eases back to where it should be
char line[40];
byte length = 0;

void setup() {
  Serial.begin(115200);
  pinMode(STOP, INPUT_PULLUP);
  for (int i = 0; i < AXES; i++) pinMode(SERVOS[i], OUTPUT);
}

void obey() {
  if (line[0] != 'M') return;
  long value[AXES];
  char* p = line + 1;
  for (int i = 0; i < AXES; i++) {
    char* end;
    value[i] = strtol(p, &end, 10);
    if (end == p || value[i] < -1000 || value[i] > 1000) return;  // garbled, the next one is 10 ms away
    p = end;
  }
  for (int i = 0; i < AXES; i++) target[i] = value[i];
  heard = millis();
}

void listen() {
  while (Serial.available()) {
    char c = Serial.read();
    if (c == '\n') {
      line[length] = 0;
      if (length < sizeof line - 1) obey();
      length = 0;
    } else if (length < sizeof line - 1) {
      line[length++] = c;
    }
  }
}

void move() {
  bool stopped = digitalRead(STOP) == HIGH;
  if (stopped && !armed) return;
  armed = true;
  bool quiet = millis() - heard > QUIET;
  for (int i = 0; i < AXES; i++) {
    int away = (quiet ? 0 : target[i]) - at[i];
    settled[i] = !stopped && !quiet && (settled[i] || abs(away) <= HOME_STEP);
    int step = stopped ? 0 : settled[i] ? STEP : HOME_STEP;
    at[i] += constrain(away, -step, step);
    digitalWrite(SERVOS[i], HIGH);
    delayMicroseconds(MIDDLE[i] + (long)TRAVEL[i] * at[i] / 1000);
    digitalWrite(SERVOS[i], LOW);
  }
}

void report() {
  bool all = millis() - told > 1000;
  for (int i = 0; i < DIALS; i++) {
    int v = analogRead(KNOBS[i]);
    if (!all && abs(v - dial[i]) < NOISE) continue;
    if (abs(v - dial[i]) >= NOISE) dial[i] = v;
    Serial.print("K ");
    Serial.print(i);
    Serial.print(' ');
    Serial.println(constrain(map(dial[i], 0, KNOB_MAX, 0, 1000), 0, 1000));
  }
  if (all) {
    told = millis();
    Serial.print("E ");
    Serial.println(digitalRead(STOP) == HIGH ? 1 : 0);
  }
}

void loop() {
  listen();
  if (millis() - frame >= 20) {  // servos want a pulse every 20 ms
    frame = millis();
    move();
    report();
  }
}
