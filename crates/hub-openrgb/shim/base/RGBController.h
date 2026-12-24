// Stands in for the RGBController of OpenRGB. It has what the controllers use, without a thread
// for each of them, the callbacks and the description for other programs: DetectionManager calls
// the updates.
#pragma once

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <mutex>
#include <shared_mutex>
#include <string>
#include <thread>
#include <vector>
#include <nlohmann/json.hpp>
#include "RGBControllerInterface.h"

class RGBController
{
public:
    RGBController() {}
    virtual ~RGBController();

    void                    Shutdown() {}

    std::string             GetName()       { return(name); }
    device_type             GetDeviceType() { return(type); }
    unsigned int            GetModeCount()  { return((unsigned int)modes.size()); }
    void                    SetAllColors(RGBColor color) { colors.assign(colors.size(), color); }
    virtual void            SetDeviceSpecificConfiguration(nlohmann::json) {}

    void                    SetActiveMode(int mode)
    {
        if(mode >= 0 && mode < (int)modes.size())
        {
            active_mode = mode;
        }
    }
    void                    SignalUpdate(unsigned int) {}

    // Some controllers ask for this from their own threads, to keep a device from going back to
    // its own lights. It happens soon after, on another thread.
    void                    UpdateLEDs()            { UpdateLEDsInternal(); }
    void                    UpdateZoneLEDs(int)     { UpdateLEDsInternal(); }
    void                    UpdateLEDsInternal();

protected:
    std::string             description;
    std::string             location;
    std::string             name;
    std::string             serial;
    std::string             vendor;
    std::string             version;
    std::string             configuration;

    int                     active_mode = 0;
    controller_flags        flags       = 0;
    device_type             type        = DEVICE_TYPE_UNKNOWN;

    std::vector<RGBColor>   colors;
    std::vector<led>        leds;
    std::vector<mode>       modes;
    std::vector<zone>       zones;

    unsigned int            LEDsInZone(unsigned int zone);
    void                    SetupColors();

    virtual void            DeviceConfigureDevice() {}
    virtual void            DeviceConfigureZone(int) {}

    virtual void            DeviceUpdateLEDs() {}
    virtual void            DeviceUpdateZoneLEDs(int) {}
    virtual void            DeviceUpdateSingleLED(int) {}

    virtual void            DeviceUpdateMode() {}
    virtual void            DeviceUpdateZoneMode(int) {}
    virtual void            DeviceSaveMode() {}

    virtual void            DeviceUpdateDeviceSpecificConfiguration() {}
    virtual void            DeviceUpdateDeviceSpecificZoneConfiguration(int) {}

private:
    friend class            DetectionManager;
    friend class            Updates;

    // Held during every update.
    std::mutex              device;
    bool                    waiting = false;
};
