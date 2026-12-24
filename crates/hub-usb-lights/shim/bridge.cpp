// Finds and controls the USB devices for Rust.
//
// Parts follow DetectionManager.cpp of OpenRGB (GPL-2.0-or-later).

#include <algorithm>
#include <memory>
#include "DetectionManager.h"
#include "LogManager.h"
#include "gate_list.h"

DetectionManager* DetectionManager::get()
{
    static DetectionManager* instance = new DetectionManager;
    return(instance);
}

bool DetectionManager::Detector::fits(const hid_device_info* info) const
{
    return(info->vendor_id == vid && info->product_id == pid
        && (interface_number == HID_INTERFACE_ANY   || info->interface_number == interface_number)
        && (page             == HID_USAGE_PAGE_ANY  || info->usage_page == page)
        && (usage            == HID_USAGE_ANY       || info->usage == usage)
        && (bus              == HID_BUS_ANY         || info->bus_type == bus));
}

void DetectionManager::RegisterRGBController(RGBController* controller, const std::string& path)
{
    unsigned int product = gate_product(path);
    // Nobody can say how many LEDs hang on a header. More than there are do no harm.
    const unsigned int ASSUMED = 60;
    for(unsigned int i = 0; i < controller->zones.size(); i++)
    {
        zone& z = controller->zones[i];
        if((z.flags & ZONE_FLAG_MANUALLY_CONFIGURABLE_SIZE) && z.leds_count == 0 && z.leds_max > 0)
        {
            z.leds_count = std::max(z.leds_min, std::min(z.leds_max, ASSUMED));
            z.flags     |= ZONE_FLAG_MANUALLY_CONFIGURED_SIZE;
            std::lock_guard<std::mutex> device(controller->device);
            controller->DeviceConfigureZone((int)i);
        }
    }
    std::lock_guard<std::mutex> lock(access);
    controllers.push_back({ controller, product });
}

void DetectionManager::Detect()
{
    std::unique_ptr<hid_device_info, decltype(&hid_free_enumeration)> all(hid_enumerate(0, 0), hid_free_enumeration);
    for(hid_device_info* info = all.get(); info != nullptr; info = info->next)
    {
        for(const Detector& detector : detectors)
        {
            if(!detector.fits(info))
            {
                continue;
            }
            current = info->path;
            // One device that fails does not keep the others from working.
            try
            {
                DetectedControllers found = detector.function(info, detector.name);
                for(RGBController* controller : found)
                {
                    RegisterRGBController(controller);
                }
                if(!found.empty())
                {
                    break;
                }
            }
            catch(const std::exception& error)
            {
                LOG_ERROR("%s: %s", detector.name.c_str(), error.what());
            }
        }
    }
}

json DetectionManager::Describe()
{
    std::lock_guard<std::mutex> lock(access);
    json list = json::array();
    for(const Found& found : controllers)
    {
        RGBController* c = found.controller;
        std::lock_guard<std::mutex> device(c->device);
        json zones = json::array();
        for(unsigned int i = 0; i < c->zones.size(); i++)
        {
            zones.push_back({ { "name", c->zones[i].name }, { "leds", c->LEDsInZone(i) } });
        }
        json modes = json::array();
        for(const mode& m : c->modes)
        {
            modes.push_back(
            {
                { "name", m.name }, { "flags", m.flags },
                { "speed", { m.speed_min, m.speed_max } },
                { "brightness", { m.brightness_min, m.brightness_max } },
                { "colors", { m.colors_min, m.colors_max } },
            });
        }
        list.push_back(
        {
            { "product", found.product }, { "name", c->name }, { "kind", c->type },
            { "zones", zones }, { "modes", modes },
        });
    }
    return(list);
}

json DetectionManager::Known()
{
    json list = json::array();
    for(const Detector& d : detectors)
    {
        list.push_back({ d.name, d.vid, d.pid, d.interface_number, d.page, d.usage, d.bus });
    }
    return(list);
}

void DetectionManager::Apply(std::size_t index, std::size_t mode_index, const Look& look, const std::vector<RGBColor>& mode_colors, RGBColor color)
{
    std::unique_lock<std::mutex> lock(access);
    RGBController* c = controllers.at(index).controller;
    controllers[index].shown = -1;
    lock.unlock();
    std::lock_guard<std::mutex> device(c->device);
    mode& m         = c->modes.at(mode_index);
    m.brightness    = look.brightness;
    m.speed         = look.speed;
    m.direction     = look.direction;
    m.color_mode    = look.color_mode;
    if(look.color_mode == MODE_COLORS_MODE_SPECIFIC)
    {
        m.colors    = mode_colors;
    }
    // Before the mode, as some controllers send the colors together with it.
    std::fill(c->colors.begin(), c->colors.end(), color);
    c->active_mode  = (int)mode_index;
    c->DeviceUpdateMode();
    if(look.color_mode == MODE_COLORS_PER_LED && !c->colors.empty())
    {
        c->DeviceUpdateLEDs();
    }
}

// Sends one frame, and changes to its mode only when needed.
void DetectionManager::Show(std::size_t index, std::size_t mode_index, const RGBColor* colors, std::size_t count)
{
    std::unique_lock<std::mutex> lock(access);
    Found& found     = controllers.at(index);
    RGBController* c = found.controller;
    bool change      = found.shown != (int)mode_index;
    found.shown      = (int)mode_index;
    lock.unlock();
    std::lock_guard<std::mutex> device(c->device);
    mode& m = c->modes.at(mode_index);
    std::copy_n(colors, std::min(count, c->colors.size()), c->colors.begin());
    if(change)
    {
        m.brightness   = m.brightness_max;
        m.color_mode   = MODE_COLORS_PER_LED;
        c->active_mode = (int)mode_index;
        c->DeviceUpdateMode();
    }
    c->DeviceUpdateLEDs();
}

/*---------------------------------------------------------*\
| For Rust. Texts stay valid until the next call.           |
\*---------------------------------------------------------*/
template<typename Action> static bool attempt(Action action)
{
    try
    {
        action();
        return(true);
    }
    catch(const std::exception& error)
    {
        LOG_ERROR("%s", error.what());
        return(false);
    }
}

static const char* text(const json& value)
{
    static std::string kept;
    kept = value.dump(-1, ' ', false, json::error_handler_t::replace);
    return(kept.c_str());
}

// Some controllers print. That would end up among the answers.
extern "C" void usb_mute() { freopen("NUL", "w", stdout); }

// Without waiting for the threads of the controllers.
extern "C" void usb_exit() { _exit(0); }

// Call once.
extern "C" bool usb_detect(const unsigned int* products, size_t count)
{
    gate_allow(products, count);
    return(hid_init() == 0 && attempt([] { DetectionManager::get()->Detect(); }));
}

extern "C" const char* usb_describe() { return(text(DetectionManager::get()->Describe())); }

extern "C" const char* usb_known() { return(text(DetectionManager::get()->Known())); }

extern "C" bool usb_apply(size_t controller, size_t mode, const Look* look, const RGBColor* colors, size_t count, RGBColor color)
{
    return(attempt([&] { DetectionManager::get()->Apply(controller, mode, *look, std::vector<RGBColor>(colors, colors + count), color); }));
}

extern "C" bool usb_show(size_t controller, size_t mode, const RGBColor* colors, size_t count)
{
    return(attempt([&] { DetectionManager::get()->Show(controller, mode, colors, count); }));
}
