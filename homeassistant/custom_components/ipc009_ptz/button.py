"""Button entities, one per rust-motor-api endpoint, under one device."""
from __future__ import annotations

import logging

from homeassistant.components.button import ButtonEntity
from homeassistant.config_entries import ConfigEntry
from homeassistant.core import HomeAssistant
from homeassistant.helpers.aiohttp_client import async_get_clientsession
from homeassistant.helpers.entity import DeviceInfo
from homeassistant.helpers.entity_platform import AddEntitiesCallback

from .const import BUTTONS, CONF_API_URL, CONF_NAME, DOMAIN

_LOGGER = logging.getLogger(__name__)


async def async_setup_entry(
    hass: HomeAssistant, entry: ConfigEntry, async_add_entities: AddEntitiesCallback
) -> None:
    async_add_entities(
        Ipc009Button(hass, entry, key, label, icon, path, timeout)
        for key, label, icon, path, timeout in BUTTONS
    )


class Ipc009Button(ButtonEntity):
    _attr_has_entity_name = True

    def __init__(
        self,
        hass: HomeAssistant,
        entry: ConfigEntry,
        key: str,
        label: str,
        icon: str,
        path: str,
        timeout: int,
    ) -> None:
        self._hass = hass
        self._api_url = entry.data[CONF_API_URL].rstrip("/")
        self._path = path
        self._timeout = timeout
        self._attr_name = label
        self._attr_icon = icon
        self._attr_unique_id = f"{entry.entry_id}_{key}"
        self._attr_device_info = DeviceInfo(
            identifiers={(DOMAIN, entry.entry_id)},
            name=entry.data[CONF_NAME],
            manufacturer="Xiaomi/Chuangmi (reverse-engineered, no cloud)",
            model="chuangmi.camera.ipc009",
        )

    async def async_press(self) -> None:
        session = async_get_clientsession(self._hass)
        url = f"{self._api_url}{self._path}"
        try:
            async with session.post(url, timeout=self._timeout) as resp:
                text = await resp.text()
                if resp.status != 200:
                    _LOGGER.warning("ipc009_ptz: %s -> HTTP %s: %s", url, resp.status, text)
        except Exception as err:  # noqa: BLE001 - surfacing any failure as a log line is enough here
            _LOGGER.error("ipc009_ptz: request to %s failed: %s", url, err)
