// Stands in for the LogManager of OpenRGB: writes to the standard error output.
#pragma once

#include <fstream>
#include <mutex>
#include <vector>
#include <nlohmann/json.hpp>
#include "filesystem.h"

enum
{
    LL_FATAL,
    LL_ERROR,
    LL_WARNING,
    LL_INFO,
    LL_VERBOSE,
    LL_DEBUG,
    LL_TRACE,
    LL_DIALOG,
};

#define SMBUS_CHECK_DEVICE_MESSAGE_EN   "[%s] Bus %02d is a motherboard and the subvendor matches the one for %s, looking for a device at 0x%02X"
#define SMBUS_CHECK_DEVICE_FAILURE_EN   "[%s] Bus %02d is not a motherboard or the subvendor does not match the one for %s, skipping detection"

class LogManager
{
public:
    static LogManager* get();
    unsigned int GetLogLevel();
    void LogEntry(const char* file, int line, unsigned int level, const char* format, ...);
};

#define LogAppend(level, ...)   LogManager::get()->LogEntry(__FILE__, __LINE__, level, __VA_ARGS__)
#define LOG_FATAL(...)          LogAppend(LL_FATAL,     __VA_ARGS__)
#define LOG_ERROR(...)          LogAppend(LL_ERROR,     __VA_ARGS__)
#define LOG_WARNING(...)        LogAppend(LL_WARNING,   __VA_ARGS__)
#define LOG_INFO(...)           LogAppend(LL_INFO,      __VA_ARGS__)
#define LOG_VERBOSE(...)        LogAppend(LL_VERBOSE,   __VA_ARGS__)
#define LOG_DEBUG(...)          LogAppend(LL_DEBUG,     __VA_ARGS__)
#define LOG_TRACE(...)          LogAppend(LL_TRACE,     __VA_ARGS__)
#define LOG_DIALOG(...)         LogAppend(LL_DIALOG,    __VA_ARGS__)
