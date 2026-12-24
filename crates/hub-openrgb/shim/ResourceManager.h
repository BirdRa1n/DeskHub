// Stands in for the ResourceManager of OpenRGB.
#pragma once

#include <vector>
#include "DetectionManager.h"
#include "SettingsManager.h"

class ResourceManager
{
public:
    static ResourceManager* get();
    SettingsManager* GetSettingsManager() { return(&settings); }

private:
    SettingsManager settings;
};
