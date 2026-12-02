const {
  InstanceBase,
  InstanceStatus,
  runEntrypoint,
} = require("@companion-module/base");
const WebSocket = require("ws");
const { version: MODULE_VERSION } = require("./package.json");
const { normaliseCountdownTarget } = require("./lib/time");
const {
  applyVariablesMessage,
  forgetUndefinedVariables,
} = require("./lib/variable-batch");
const {
  legacyPreachLimitSeconds,
  legacyLiveEnabled,
  UPGRADE_SCRIPTS,
} = require("./lib/upgrade-scripts");
const {
  DEFAULT_OUTPUT,
  isStreamCommand,
  streamActionOptions,
  sceneOption,
  buildStreamPayload,
  isOverlayActive,
  isSceneActive,
  isNameplateCommand,
  nameplateActionOptions,
  buildNameplateInvocation,
  isNameplateActive,
  nameplateChoices,
  nameplateVariableIds,
  nameplatePresets,
  nameplateSlotOption,
  isNameplateSlotActive,
  nameplateGridPresets,
  slotIdVariable,
} = require("./lib/stream");
const {
  normaliseCatalog,
  catalogEquals,
  stageLayoutChoices,
  streamOutputChoices,
  streamSceneChoices,
  streamPresetChoices,
} = require("./lib/catalog");

const VARIABLE_DEFINITIONS = [
  "stage_layout_code",
  "song_name",
  "band_name",
  "stage_layout_name",
  "stage_layout_description",
  "stage_presentation_id",
  "stage_presentation_name",
  "stage_current_slide_id",
  "stage_current_main",
  "stage_current_translation",
  "stage_current_stage",
  "stage_current_group",
  "stage_next_slide_id",
  "stage_next_main",
  "stage_next_translation",
  "stage_next_stage",
  "stage_next_group",
  "timer_countdown_state",
  "timer_countdown_target",
  "timer_countdown_remaining_seconds",
  "timer_countdown_remaining_hms",
  "timer_countdown_remaining_mmss",
  "timer_countdown_remaining_hhmm",
  "timer_countdown_remaining_readable",
  "timer_preach_state",
  "timer_preach_elapsed_seconds",
  "timer_preach_elapsed_hms",
  "timer_preach_elapsed_mmss",
  "timer_preach_elapsed_hhmm",
  "timer_preach_elapsed_readable",
  "timer_preach_limit_seconds",
  "bible_translation_code",
  "bible_translation_name",
  "bible_reference",
  "bible_text",
  "bible_triggered_at",
  "broadcast_live",
  "live_ws_connected",
  "stream_scene",
  "stream_overlays",
];

const COMMANDS = [
  { id: "timer.start_countdown", label: "Timer: start countdown" },
  { id: "timer.pause_countdown", label: "Timer: pause countdown" },
  { id: "timer.reset_countdown", label: "Timer: reset countdown" },
  {
    id: "timer.set_countdown_target",
    label: "Timer: set countdown target (HH:MM or minutes)",
  },
  { id: "timer.start_preach", label: "Timer: start preach" },
  { id: "timer.pause_preach", label: "Timer: pause preach" },
  { id: "timer.reset_preach", label: "Timer: reset preach" },
  { id: "timer.set_preach_limit", label: "Timer: set preach limit (minutes)" },
  { id: "timer.clear_preach_limit", label: "Timer: clear preach limit" },
  { id: "stage.layout", label: "Stage: set layout" },
  { id: "stage.set", label: "Stage: set presentation/slide" },
  { id: "bible.trigger", label: "Bible: trigger passage" },
  { id: "bible.clear", label: "Bible: clear passage" },
  { id: "broadcast.set_live", label: "Broadcast: set live state" },
  { id: "stream_scene_set", label: "Stream: set base scene (by name)" },
  { id: "stream_scene_clear", label: "Stream: clear base scene" },
  { id: "stream_overlay_on", label: "Stream: overlay on (by name)" },
  { id: "stream_overlay_off", label: "Stream: overlay off (by name)" },
  { id: "stream_overlay_toggle", label: "Stream: overlay toggle (by name)" },
  { id: "stream_clear", label: "Stream: clear base + all overlays" },
  {
    id: "stream_preset_switch",
    label: "Stream: switch composition preset (every output)",
  },
  { id: "stream_nameplate_show", label: "Stream: show nameplate (menovka)" },
  { id: "stream_nameplate_song", label: "Stream: show song nameplate" },
  { id: "stream_nameplate_toggle", label: "Stream: toggle nameplate (menovka)" },
  { id: "stream_nameplate_hide", label: "Stream: hide nameplate" },
  {
    id: "stream_nameplate_slot",
    label: "Stream: nameplate grid slot (menovka podľa pozície)",
  },
];

class PresenterInstance extends InstanceBase {
  constructor(internal) {
    super(internal);
    this.ws = null;
    this.reconnectTimer = null;
    this.variables = new Map();
    // #779: the lower-third plate list (from the server's `nameplates` message).
    // Drives dynamic per-plate variable defs, action dropdown choices, the
    // active feedback's choices, and the presets.
    this.nameplates = [];
    // #814: the server catalog (stage layouts + stream outputs/scenes), from
    // the `catalog` message. `null` until the first one — the dropdowns then
    // use the static fallbacks in `lib/catalog.js`.
    this.catalog = null;
  }

  // #814: dropdown choices for the stream actions, from the catalog.
  _streamChoices() {
    return {
      outputs: streamOutputChoices(this.catalog, DEFAULT_OUTPUT),
      baseScenes: streamSceneChoices(this.catalog, "base"),
      overlayScenes: streamSceneChoices(this.catalog, "overlay"),
      presets: streamPresetChoices(this.catalog),
    };
  }

  // #779: the variable-definition id set = static defs ∪ per-plate nameplate ids.
  _variableIds() {
    return [...VARIABLE_DEFINITIONS, ...nameplateVariableIds(this.nameplates)];
  }

  getConfigFields() {
    return [
      {
        type: "static-text",
        id: "info",
        label: "Presenter Companion Service",
        width: 12,
        value:
          "Enable the Companion websocket inside Presenter (Settings → Services) and assign a unique port. Point this module at the matching host and port; defaults target the demo container.",
      },
      {
        type: "textinput",
        id: "host",
        label: "Host or IP",
        width: 6,
        default: "10.77.9.205",
        placeholder: "10.77.9.205",
      },
      {
        type: "number",
        id: "port",
        label: "Port",
        width: 3,
        min: 1,
        max: 65535,
        default: 18175,
      },
      {
        type: "checkbox",
        id: "secure",
        label: "Use TLS (wss://)",
        width: 3,
        default: false,
      },
      {
        type: "textinput",
        id: "token",
        label: "Token (optional)",
        width: 6,
        default: "",
      },
      {
        type: "number",
        id: "reconnect",
        label: "Auto-reconnect (ms)",
        width: 6,
        default: 2000,
        min: 0,
      },
    ];
  }

  async init(config) {
    this.log("info", `Presenter Companion WS v${MODULE_VERSION} loaded`);
    this.config = config;
    this.updateStatus(InstanceStatus.Connecting);
    this._setupVariables();
    this._setupActions();
    this._setupFeedbacks();
    this._setupPresets();
    this._connect();
  }

  async destroy() {
    if (this.ws) {
      this.ws.removeAllListeners();
      this.ws.terminate();
      this.ws = null;
    }
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  configUpdated(config) {
    this.config = config;
    this._connect();
  }

  _connect() {
    if (!this.config.host || !this.config.port) {
      this.updateStatus(InstanceStatus.BadConfig, "Missing host or port");
      return;
    }

    if (this.ws) {
      this.ws.removeAllListeners();
      this.ws.terminate();
      this.ws = null;
    }
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }

    const scheme = this.config.secure ? "wss" : "ws";
    const url = `${scheme}://${this.config.host}:${this.config.port}/companion/ws`;

    this.log("debug", `Connecting to ${url}`);

    try {
      this.ws = new WebSocket(url);

      this.ws.addEventListener("open", () => {
        this.log("info", `Connected to Presenter: ${url}`);
        this.updateStatus(InstanceStatus.Ok);

        const hello = {
          type: "hello",
          client: "Companion",
          instanceName: this.label || "Companion",
        };
        if (this.config.token) {
          hello.token = this.config.token;
        }
        this.ws.send(JSON.stringify(hello));
        this._updateVariable("live_ws_connected", "true");
      });

      this.ws.addEventListener("message", (event) => {
        try {
          const parsed = JSON.parse(event.data.toString());
          this._handleMessage(parsed);
        } catch (error) {
          this.log("error", `Failed to parse message: ${error}`);
        }
      });

      this.ws.addEventListener("close", (event) => {
        this.log(
          "warn",
          `Presenter socket closed (${event.code}): ${event.reason}`,
        );
        this.updateStatus(InstanceStatus.Disconnected, `Closed ${event.code}`);
        this._updateVariable("live_ws_connected", "false");
        this._scheduleReconnect();
      });

      this.ws.addEventListener("error", (err) => {
        this.log("error", `WebSocket error: ${err.message}`);
      });
    } catch (error) {
      this.log("error", `Connection error: ${error}`);
      this.updateStatus(InstanceStatus.ConnectionFailure, error.message);
      this._scheduleReconnect();
    }
  }

  _scheduleReconnect() {
    if (!this.config.reconnect || this.config.reconnect <= 0) return;
    if (this.reconnectTimer) return;

    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      this._connect();
    }, this.config.reconnect);
  }

  _handleMessage(msg) {
    switch (msg.type) {
      case "welcome":
        this.log("debug", "Received welcome from Presenter");
        break;
      case "variables": {
        // applyVariablesMessage returns the number of setVariableValues calls
        // made (1 when ≥1 value changed, 0 otherwise). Re-evaluate feedbacks
        // ONCE per message that actually changed something — never per variable
        // (that would reintroduce the #265 fan-out). The allowlist is dynamic
        // (#779) so the server's per-plate `nameplate_<id>_*` values are accepted.
        const changed = applyVariablesMessage(msg, this._variableIds(), this);
        if (changed) {
          this.checkFeedbacks();
        }
        break;
      }
      case "nameplates": {
        // #779: the plate list changed — restore it, then rebuild the dynamic
        // variable defs, action dropdown choices, the active feedback's choices,
        // and the presets so a button can show + toggle each plate.
        this.nameplates = Array.isArray(msg.plates) ? msg.plates : [];
        this._setupVariables();
        // #870: forget the values of variables that left the definitions
        // (slots past 11, a deleted plate's), so a later identical value is
        // sent again instead of being diffed away as "unchanged".
        forgetUndefinedVariables(this.variables, this._variableIds());
        this._setupActions();
        this._setupFeedbacks();
        this._setupPresets();
        this.checkFeedbacks();
        break;
      }
      case "catalog": {
        // #814: layouts / outputs / scenes changed — rebuild the dropdowns of
        // the actions + feedbacks. Skip an identical catalog (a reconnect).
        const next = normaliseCatalog(msg);
        if (catalogEquals(this.catalog, next)) break;
        this.catalog = next;
        this.log(
          "info",
          `Presenter catalog: ${next.layouts.length} layouts, ${next.stream.length} stream outputs`,
        );
        this._setupActions();
        this._setupFeedbacks();
        this.checkFeedbacks();
        break;
      }
      case "ack":
        this.log("debug", `Ack from server: ${msg.command}`);
        break;
      case "error":
        this.log("error", `Presenter error: ${msg.message}`);
        break;
      default:
        this.log("debug", `Unhandled message type: ${msg.type}`);
    }
  }

  _updateVariable(name, value) {
    if (!this._variableIds().includes(name)) {
      return;
    }
    const previous = this.variables.get(name);
    if (previous !== value) {
      this.setVariableValues({ [name]: value });
      this.variables.set(name, value);
      // Single-variable path (only `live_ws_connected` on connect/disconnect —
      // never a loop), so re-evaluating feedbacks here is the on-connection
      // -state-change trigger and does not reintroduce the #265 fan-out.
      this.checkFeedbacks();
    }
  }

  _setupVariables() {
    const defs = this._variableIds().map((name) => ({
      variableId: name,
      name,
    }));
    this.setVariableDefinitions(defs);
  }

  // #870: the "Menovky — mriežka" grid first (song + slots 1..11; label and
  // press both resolve the slot server-side from one plate list), then the
  // #779 presets — one button per person plate + the song button. Button text
  // is the plate's variables, the down action toggles it, and the active
  // feedback lights it. Rebuilt whenever the plate list changes.
  _setupPresets() {
    this.setPresetDefinitions({
      ...nameplateGridPresets(),
      ...nameplatePresets(this.nameplates),
    });
  }

  _setupActions() {
    const actions = {};

    COMMANDS.forEach((cmd) => {
      actions[cmd.id] = {
        name: cmd.label,
        options: this._commandOptionsFor(cmd.id),
        callback: (event) => this._sendCommand(cmd.id, event.options || {}),
      };
    });

    this.setActionDefinitions(actions);
  }

  _commandOptionsFor(commandId) {
    if (isStreamCommand(commandId)) {
      return streamActionOptions(commandId, this._streamChoices());
    }
    if (isNameplateCommand(commandId)) {
      return nameplateActionOptions(
        commandId,
        this.nameplates,
        streamOutputChoices(this.catalog, DEFAULT_OUTPUT),
      );
    }
    switch (commandId) {
      case "timer.set_countdown_target":
        return [
          {
            type: "textinput",
            id: "target",
            label: "Countdown target (HH:MM or minutes)",
            placeholder: "00:15",
            default: "00:15",
          },
        ];
      case "stage.layout":
        return [
          {
            type: "dropdown",
            id: "code",
            label: "Stage layout",
            default: "worship-snv",
            choices: stageLayoutChoices(this.catalog),
            allowCustom: true,
          },
        ];
      case "bible.trigger":
        return [
          {
            type: "textinput",
            id: "translation",
            label: "Translation code",
            default: "KJV",
          },
          {
            type: "textinput",
            id: "book",
            label: "Book",
            default: "John",
          },
          {
            type: "number",
            id: "chapter",
            label: "Chapter",
            default: 3,
            min: 1,
          },
          {
            type: "number",
            id: "verseStart",
            label: "Verse start",
            default: 16,
            min: 1,
          },
          {
            type: "number",
            id: "verseEnd",
            label: "Verse end (optional)",
            default: 0,
            min: 0,
          },
        ];
      case "timer.set_preach_limit":
        return [
          {
            type: "number",
            id: "minutes",
            label: "Limit (minutes)",
            default: 45,
            min: 1,
            max: 240,
          },
        ];
      case "stage.set":
        return [
          {
            type: "textinput",
            id: "presentationId",
            label: "Presentation ID (UUID)",
            default: "",
          },
          {
            type: "textinput",
            id: "currentSlideId",
            label: "Current Slide ID (UUID)",
            default: "",
          },
          {
            type: "textinput",
            id: "nextSlideId",
            label: "Next Slide ID (UUID, optional)",
            default: "",
          },
        ];
      case "broadcast.set_live":
        return [
          {
            type: "dropdown",
            id: "state",
            label: "Live state",
            choices: [
              { id: "on", label: "Live ON" },
              { id: "off", label: "Live OFF" },
            ],
            default: "on",
          },
        ];
      default:
        return [];
    }
  }

  _setupFeedbacks() {
    const feedbacks = {};

    VARIABLE_DEFINITIONS.forEach((name) => {
      feedbacks[`text_${name}`] = {
        // A boolean callback needs a boolean feedback with `defaultStyle`
        // (#780): an "advanced" feedback must return a style object, so the
        // boolean was silently ignored and the button never lit.
        type: "boolean",
        name: `Text equals: ${name}`,
        options: [
          {
            type: "textinput",
            id: "value",
            label: "Expected value",
            default: "",
          },
        ],
        defaultStyle: {
          color: 0xffffff,
          bgcolor: 0xff0000,
        },
        callback: (feedback) => {
          const expected = feedback.options.value ?? "";
          const current = this.variables.get(name) ?? "";
          return current === expected;
        },
      };
    });

    // Purpose-built boolean feedbacks for stream scenes/overlays (#780). These
    // match how the server actually publishes state: `stream_overlays` is a
    // comma-joined list of active overlay names, so exact equality on the whole
    // string breaks the moment a second overlay is on — membership is correct.
    // `stream_scene` is the single active base scene. Both are case-insensitive.
    // #814: the scene option is a catalog dropdown of the DEFAULT output's
    // scenes (the only output these variables track), allowCustom so a stored
    // name keeps working.
    feedbacks["stream_overlay_active"] = {
      type: "boolean",
      name: "Stream: overlay active (by name)",
      options: [
        sceneOption(
          streamSceneChoices(this.catalog, "overlay", DEFAULT_OUTPUT),
          "Overlay scene (matched case-insensitively)",
        ),
      ],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0x00aa00,
      },
      callback: (feedback) =>
        isOverlayActive(
          this.variables.get("stream_overlays"),
          feedback.options.scene,
        ),
    };

    feedbacks["stream_scene_active"] = {
      type: "boolean",
      name: "Stream: base scene active (by name)",
      options: [
        sceneOption(
          streamSceneChoices(this.catalog, "base", DEFAULT_OUTPUT),
          "Base scene (matched case-insensitively)",
        ),
      ],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0x00aa00,
      },
      callback: (feedback) =>
        isSceneActive(
          this.variables.get("stream_scene"),
          feedback.options.scene,
        ),
    };

    // #779: lit while a given plate (a person plate id, or "song") is on air.
    // Matches the server's `nameplate_active_id` variable exactly. The dropdown
    // choices track the live plate list (rebuilt on each `nameplates` message).
    feedbacks["stream_nameplate_active"] = {
      type: "boolean",
      name: "Stream: nameplate active (menovka on air)",
      options: [
        {
          type: "dropdown",
          id: "target",
          label: "Menovka",
          default: "song",
          choices: nameplateChoices(this.nameplates, true),
          allowCustom: true,
        },
      ],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0x00aa00,
      },
      callback: (feedback) =>
        isNameplateActive(
          this.variables.get("nameplate_active_id"),
          feedback.options.target,
        ),
    };

    // #870: lit while the plate in grid slot N is on air — the slot's
    // `nameplate_slot_<n>_id` is non-empty and equals `nameplate_active_id`
    // (an empty slot never lights). The slot labels track the plate list.
    feedbacks["stream_nameplate_slot_active"] = {
      type: "boolean",
      name: "Stream: nameplate grid slot on air (menovka podľa pozície)",
      options: [nameplateSlotOption(this.nameplates)],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0x00aa00,
      },
      callback: (feedback) =>
        isNameplateSlotActive(this.variables, feedback.options.slot),
    };

    feedbacks["countdown_running"] = {
      type: "boolean",
      name: "Countdown running",
      options: [],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0x00ff00,
      },
      callback: () => this.variables.get("timer_countdown_state") === "running",
    };

    feedbacks["preach_running"] = {
      type: "boolean",
      name: "Preach running",
      options: [],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0x00ff00,
      },
      callback: () => this.variables.get("timer_preach_state") === "running",
    };

    feedbacks["broadcast_live"] = {
      type: "boolean",
      name: "Broadcast is live",
      options: [],
      defaultStyle: {
        color: 0xffffff,
        bgcolor: 0xff0000,
      },
      callback: () => this.variables.get("broadcast_live") === "true",
    };

    this.setFeedbackDefinitions(feedbacks);
  }

  _sendCommand(command, options = {}) {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) {
      this.log("error", "Not connected to Presenter; cannot send command");
      return;
    }

    let payload = {};

    // #779: nameplate actions resolve to their wire {command, payload} via the
    // pure builder (which may remap show+song → stream_nameplate_song), so they
    // send directly here rather than through the shared envelope below.
    if (isNameplateCommand(command)) {
      // #870: a grid slot press carries the plate id its label shows NOW (the
      // slot's `nameplate_slot_<n>_id` value, from the same cache the label
      // and feedback come from); the server refuses the press if the slot
      // changed before the new label arrived.
      const slotVariable =
        command === "stream_nameplate_slot" ? slotIdVariable(options.slot) : null;
      const invocation = buildNameplateInvocation(command, options, {
        slotPlateId: slotVariable ? this.variables.get(slotVariable) : undefined,
      });
      if (invocation.error) {
        this.log("error", invocation.error);
        return;
      }
      this.log(
        "info",
        `Presenter command ${invocation.command} ${JSON.stringify(invocation.payload)}`,
      );
      this.ws.send(
        JSON.stringify({
          type: "command",
          command: invocation.command,
          payload: invocation.payload,
        }),
      );
      return;
    }

    switch (command) {
      case "timer.set_countdown_target": {
        const targetIso = normaliseCountdownTarget(options.target || "");
        if (!targetIso) {
          this.log(
            "error",
            "Invalid duration. Use HH:MM (e.g. 00:30) or an ISO timestamp.",
          );
          return;
        }
        payload = {
          target: targetIso,
        };
        break;
      }
      case "stage.layout": {
        const code = options.code || "worship-snv";
        payload = {
          code,
        };
        break;
      }
      case "bible.trigger": {
        payload = {
          translation: options.translation || "KJV",
          book: options.book || "John",
          chapter: Number(options.chapter) || 3,
          verseStart: Number(options.verseStart) || 1,
        };
        if (Number(options.verseEnd) > 0) {
          payload.verseEnd = Number(options.verseEnd);
        }
        break;
      }
      case "timer.set_preach_limit": {
        // #805: an action saved before #249 stores only `seconds` — honour it
        // (the upgrade script migrates it; this covers a not-yet-upgraded config).
        const legacySeconds = legacyPreachLimitSeconds(options);
        payload = {
          seconds: legacySeconds ?? (Number(options.minutes) || 45) * 60,
        };
        break;
      }
      case "stage.set": {
        payload = {
          presentationId: options.presentationId || "",
          currentSlideId: options.currentSlideId || "",
        };
        if (options.nextSlideId) {
          payload.nextSlideId = options.nextSlideId;
        }
        break;
      }
      case "broadcast.set_live": {
        // #805: an action saved before #270 stores only the old `enabled`
        // checkbox — honour it (the upgrade script migrates it to `state`).
        const legacyEnabled = legacyLiveEnabled(options);
        payload = {
          enabled: legacyEnabled ?? options.state === "on",
        };
        break;
      }
      default: {
        if (isStreamCommand(command)) {
          const result = buildStreamPayload(command, options);
          if (result.error) {
            // Bad input (e.g. empty scene name) — log and skip, do not send.
            this.log("error", result.error);
            return;
          }
          payload = result.payload;
          break;
        }
        payload = {};
      }
    }

    this.log("info", `Presenter command ${command} ${JSON.stringify(payload)}`);

    const envelope = {
      type: "command",
      command,
      payload,
    };
    this.ws.send(JSON.stringify(envelope));
  }
}

runEntrypoint(PresenterInstance, UPGRADE_SCRIPTS);
