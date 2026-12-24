#pragma once

#include <cstddef>
#include <mutex>
#include <string>

// Vendor in the upper half of each number, product in the lower one.
void gate_allow(const unsigned int* products, size_t count);

// The product behind a path that was seen, or 0.
unsigned int gate_product(const std::string& path);
