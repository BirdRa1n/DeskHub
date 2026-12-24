// Stands in for the DetectionManager of OpenRGB: finds what is on the I2C and SMBus buses, once
// and on the calling thread. The registration macros are those of OpenRGB.
#pragma once

#include <chrono>
#include <cstdint>
#include <functional>
#include <memory>
#include <string>
#include <vector>
#include <nlohmann/json.hpp>
#include "i2c_smbus.h"
#include "RGBController.h"
#include "SPDWrapper.h"

using json = nlohmann::json;

typedef std::vector<RGBController*> DetectedControllers;

typedef std::function<bool()>                                                                                   I2CBusDetectorFunction;
typedef std::function<DetectedControllers()>                                                                    DeviceDetectorFunction;
typedef std::function<DetectedControllers(std::vector<i2c_smbus_interface*>&)>                                  I2CDeviceDetectorFunction;
typedef std::function<DetectedControllers(i2c_smbus_interface*, std::vector<SPDWrapper*>&, const std::string&)> I2CDRAMDeviceDetectorFunction;
typedef std::function<DetectedControllers(i2c_smbus_interface*, uint8_t, const std::string&)>                   I2CPCIDeviceDetectorFunction;

struct Look
{
    unsigned int brightness;
    unsigned int speed;
    unsigned int direction;
    unsigned int color_mode;
};

class DetectionManager
{
public:
    static DetectionManager* get();

    void RegisterI2CBus(i2c_smbus_interface* bus);
    void RegisterRGBController(RGBController* controller) { controllers.push_back(controller); }

    void Detect();
    json Describe();
    void Apply(std::size_t controller, std::size_t mode, const Look& look, const std::vector<RGBColor>& mode_colors, RGBColor color);

    struct DRAMDetector { std::string name; I2CDRAMDeviceDetectorFunction function; uint16_t jedec; uint8_t type; };
    struct PCIDetector  { std::string name; I2CPCIDeviceDetectorFunction function; int ven, dev, subven, subdev; uint8_t address; };

    std::vector<I2CBusDetectorFunction>     bus_detectors;
    std::vector<DeviceDetectorFunction>     device_detectors;
    std::vector<I2CDeviceDetectorFunction>  i2c_detectors;
    std::vector<DRAMDetector>               dram_detectors;
    std::vector<PCIDetector>                pci_detectors;

private:
    std::vector<i2c_smbus_interface*>       buses;
    std::vector<RGBController*>             controllers;

    void Add(const DetectedControllers& found);
};

struct I2CBusDetector
{
    I2CBusDetector(I2CBusDetectorFunction f) { DetectionManager::get()->bus_detectors.push_back(f); }
};
struct DeviceDetector
{
    DeviceDetector(std::string, DeviceDetectorFunction f) { DetectionManager::get()->device_detectors.push_back(f); }
};
struct I2CDeviceDetector
{
    I2CDeviceDetector(std::string, I2CDeviceDetectorFunction f) { DetectionManager::get()->i2c_detectors.push_back(f); }
};
struct I2CDRAMDeviceDetector
{
    I2CDRAMDeviceDetector(std::string name, I2CDRAMDeviceDetectorFunction f, uint16_t jedec, uint8_t type)
    {
        DetectionManager::get()->dram_detectors.push_back({ name, f, jedec, type });
    }
};
struct I2CPCIDeviceDetector
{
    I2CPCIDeviceDetector(std::string name, I2CPCIDeviceDetectorFunction f, int ven, int dev, int subven, int subdev, uint8_t address)
    {
        DetectionManager::get()->pci_detectors.push_back({ name, f, ven, dev, subven, subdev, address });
    }
};

#define REGISTER_DETECTOR(name, func)                                                   static DeviceDetector        device_detector_obj_##func(name, func)
#define REGISTER_I2C_DETECTOR(name, func)                                               static I2CDeviceDetector     device_detector_obj_##func(name, func)
#define REGISTER_I2C_DETECTOR_DISABLED(name, func)
#define REGISTER_I2C_DRAM_DETECTOR(name, func, jedec_id, dram_type)                     static I2CDRAMDeviceDetector device_detector_obj_##func##jedec_id(name, func, jedec_id, dram_type)
#define REGISTER_I2C_DRAM_DETECTOR_DISABLED(name, func, jedec_id, dram_type)
#define REGISTER_I2C_PCI_DETECTOR(name, func, ven, dev, subven, subdev, addr)           static I2CPCIDeviceDetector  device_detector_obj_##ven##dev##subven##subdev##addr##func(name, func, ven, dev, subven, subdev, addr)
#define REGISTER_I2C_PCI_DETECTOR_DISABLED(name, func, ven, dev, subven, subdev, addr)
#define REGISTER_I2C_BUS_DETECTOR(func)                                                 static I2CBusDetector        device_detector_obj_##func(func)
