// Comes before every file. The controllers look for devices themselves, and this makes them see
// and open only the products that they may use.
#pragma once

#define hid_enumerate gate_enumerate
#define hid_open      gate_open
#define hid_open_path gate_open_path
