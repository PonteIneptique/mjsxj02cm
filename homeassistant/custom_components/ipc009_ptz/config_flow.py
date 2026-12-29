"""Config flow: just three fields, no YAML needed."""
from __future__ import annotations

import voluptuous as vol

from homeassistant import config_entries

from .const import CONF_API_URL, CONF_NAME, CONF_RTSP_URL, DEFAULT_NAME, DOMAIN

DATA_SCHEMA = vol.Schema(
    {
        vol.Required(CONF_NAME, default=DEFAULT_NAME): str,
        vol.Required(CONF_API_URL, description={"suggested_value": "http://192.168.1.50:5002"}): str,
        vol.Required(
            CONF_RTSP_URL,
            description={"suggested_value": "rtsp://192.168.1.123:8554/mainstream"},
        ): str,
    }
)


class Ipc009PtzConfigFlow(config_entries.ConfigFlow, domain=DOMAIN):
    VERSION = 1

    async def async_step_user(self, user_input=None):
        errors: dict[str, str] = {}
        if user_input is not None:
            await self.async_set_unique_id(user_input[CONF_API_URL])
            self._abort_if_unique_id_configured()
            return self.async_create_entry(title=user_input[CONF_NAME], data=user_input)

        return self.async_show_form(step_id="user", data_schema=DATA_SCHEMA, errors=errors)
