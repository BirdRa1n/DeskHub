// What every controller of OpenRGB needs, whatever the bus.
//
// Parts follow RGBController.cpp of OpenRGB (GPL-2.0-or-later).

#include <algorithm>
#include <cstdarg>
#include <cstdio>
#include <windows.h>
#include "LogManager.h"
#include "ResourceManager.h"
#include "RGBController.h"

/*---------------------------------------------------------*\
| Log                                                       |
\*---------------------------------------------------------*/
LogManager* LogManager::get()
{
    static LogManager instance;
    return(&instance);
}

unsigned int LogManager::GetLogLevel()
{
    static const unsigned int level = GetEnvironmentVariableA("HUB_LOG", nullptr, 0) ? LL_DEBUG : LL_WARNING;
    return(level);
}

void LogManager::LogEntry(const char*, int, unsigned int level, const char* format, ...)
{
    if(level > GetLogLevel())
    {
        return;
    }
    va_list values;
    va_start(values, format);
    vfprintf(stderr, format, values);
    va_end(values);
    fputc('\n', stderr);
}

ResourceManager* ResourceManager::get()
{
    static ResourceManager instance;
    return(&instance);
}

/*---------------------------------------------------------*\
| Updates that controllers ask for themselves               |
\*---------------------------------------------------------*/
class Updates
{
public:
    // Never freed, as threads of controllers use it until the process ends.
    static Updates* get() { static Updates* instance = new Updates; return(instance); }

    void add(RGBController* controller)
    {
        std::lock_guard<std::mutex> guard(lock);
        if(!running)
        {
            running = true;
            std::thread([this] { run(); }).detach();
        }
        if(!controller->waiting)
        {
            controller->waiting = true;
            queue.push_back(controller);
            changed.notify_one();
        }
    }

    void forget(RGBController* controller)
    {
        std::unique_lock<std::mutex> guard(lock);
        queue.erase(std::remove(queue.begin(), queue.end(), controller), queue.end());
        finished.wait(guard, [&] { return(current != controller); });
    }

private:
    void run()
    {
        std::unique_lock<std::mutex> guard(lock);
        while(true)
        {
            changed.wait(guard, [this] { return(!queue.empty()); });
            current = queue.front();
            queue.erase(queue.begin());
            current->waiting = false;
            guard.unlock();
            {
                std::lock_guard<std::mutex> device(current->device);
                current->DeviceUpdateLEDs();
            }
            guard.lock();
            current = nullptr;
            finished.notify_all();
        }
    }

    std::mutex                  lock;
    std::condition_variable     changed;
    std::condition_variable     finished;
    std::vector<RGBController*> queue;
    RGBController*              current = nullptr;
    bool                        running = false;
};

RGBController::~RGBController() { Updates::get()->forget(this); }

void RGBController::UpdateLEDsInternal() { Updates::get()->add(this); }

/*---------------------------------------------------------*\
| RGBController                                             |
\*---------------------------------------------------------*/
unsigned int RGBController::LEDsInZone(unsigned int index)
{
    unsigned int count = zones[index].leds_count;
    bool single = zones[index].flags & ZONE_FLAG_MANUALLY_CONFIGURABLE_SIZE_EFFECTS_ONLY;
    return(single && count > 1 ? 1 : count);
}

void RGBController::SetupColors()
{
    unsigned int total = 0;
    for(unsigned int i = 0; i < zones.size(); i++)
    {
        total += LEDsInZone(i);
    }
    colors.resize(total);
    total = 0;
    for(unsigned int i = 0; i < zones.size(); i++)
    {
        unsigned int count  = LEDsInZone(i);
        zones[i].start_idx  = total;
        zones[i].colors     = count > 0 ? &colors[total] : nullptr;
        zones[i].leds       = count > 0 && !leds.empty() ? &leds[total] : nullptr;
        total              += count;
    }
}
