-- hiroen for Rex
--
-- Adds the action "Toggle hiroen" to the command palette. It opens hiroen, a read-only view of
-- a git repository (https://github.com/mei28/hiroen), in a pane that floats over the window,
-- for the repository of the focused pane. Running it again closes that pane.
--
--   require("plugins.hiroen").setup{ key = "ctrl+alt+g" }
--
-- Option:
--   key  binds the action to this key. Without it, no key is bound.
--
-- What it runs on your machine, only when you run the action:
--   $SHELL -l -i, your shell with its startup files, to ask for its PATH. It asks once, and
--     again after a configuration reload or when hiroen is not on the PATH it remembers.
--   command -v hiroen, to see whether hiroen is on that PATH.
--   git rev-parse --show-toplevel, to see whether the pane's folder is in a repository.
--   hiroen, or a page that says why it did not open, through /bin/sh.
-- It installs nothing and writes no files. Of what your startup files set, hiroen gets only PATH.

local M = {}

local TERMINAL = "com.superlogical.terminal"
local BOUNDS = { 0.08, 0.08, 0.84, 0.84 } -- x, y, width, height: fractions of the window
-- How the action knows its own pane. It closes only a floating pane with this label, so a
-- pane that you named hiroen yourself stays.
local LABEL = "hiroen (floating)"

-- Startup files print greetings, so the PATH stands between two marks. /bin/sh prints it,
-- because fish does not write a PATH the way other shells do.
local PRINT_PATH = [[/bin/sh -c 'printf "@@hiroen@@%s@@hiroen@@" "$PATH"']]
local PRINTED_PATH = "@@hiroen@@(.-)@@hiroen@@"

-- Scripts for /bin/sh. The PATH and the text arrive as $1, so sh never runs any part of them.
-- A pane closes with its program, so a page waits, and so does the reason when hiroen fails.
local SHOW_PAGE = [[printf '%s\n\nPress Return to close.' "$1"; read -r _]]
-- The sleep: Rex 1.0.1 leaves an empty pane behind when its program ends within about 0.2
-- seconds, as when you press q right after hiroen opens. So a good end waits for the rest of it.
local START_HIROEN = [[
	sleep 0.5 &
	PATH=$1; export PATH
	hiroen && wait && exit
	printf '\nIf you changed your PATH, run "rex config reload" first.'
	printf '\nRun the action again to retry. Press Return to close.'
	read -r _
]]

-- A failed Rex call returns nil and a message instead of raising an error.
local function must(what, result, err)
	if result == nil then error("hiroen: cannot " .. what .. ": " .. err, 0) end
	return result
end

-- What a function returns when hiroen cannot open: nil and the text for the page.
local function because(what, detail, next_step)
	return nil, what .. ":\n\n  " .. detail .. "\n\n" .. next_step
end

-- The window that holds the block, and the float of this file in it, if there is one.
local function find_float(block_id)
	for _, window in ipairs(must("read the session", rex.session.view({})).windows) do
		local holds_block, float = false, nil
		for _, layer in ipairs(window.layers) do
			for _, block in ipairs(layer.blocks) do
				if block.block_id == block_id then holds_block = true end
				if layer.kind == "floating" and block.label == LABEL then float = block.block_id end
			end
		end
		if holds_block then return window.window_id, float end
	end
end

local function open_float(window_id, script, argument, cwd)
	must("open the floating pane", rex.session.new_layer({
		window_id = window_id,
		bounds = BOUNDS,
		focus = true,
		layout = rex.layout.block({
			flavor = TERMINAL .. ".shell",
			label = LABEL,
			options = {
				command = { "/bin/sh", "-c", script, "sh", argument },
				cwd = cwd,
				-- Any shell here reads its startup files first, and those can take long, print,
				-- or start another shell.
				shell = "none",
			},
		}),
	}))
end

-- The folder of the program in front, such as an editor that the shell started. Rex cannot read
-- it for another user's program, such as top or sudo, so then the program that started it counts.
local function folder(block_id)
	local process, err = rex.block.call(TERMINAL, "process", { block_id = block_id })
	if process and process.foreground then
		if process.foreground.cwd then return process.foreground.cwd end
		for _, parent in ipairs(process.ancestors or {}) do
			if parent.cwd then return parent.cwd end
		end
	end
	return because("Toggle hiroen cannot tell which folder this pane is in",
		err or "Rex reports no folder for the program in it.",
		"Run the action again from a pane with a shell in a repository.")
end

-- The PATH that the startup files set. Rex's server has only the system's. -i, because many
-- people set PATH in ~/.zshrc, which a login shell does not read without it.
local function shell_path(shell)
	local problem = "Toggle hiroen cannot ask your shell for its PATH"
	local advice = "Check SHELL and your startup files, then run the action again."
	if not shell then return because(problem, "SHELL is not set.", advice) end
	local result, err = rex.exec({ shell, "-l", "-i", "-c", PRINT_PATH }, { timeout = 10 })
	if not result then return because(problem, err, advice) end
	if result.timed_out then
		return because(problem, shell .. " did not finish within 10 seconds.", advice)
	end
	local path = result.stdout:match(PRINTED_PATH)
	if path then return path end
	return because(problem, shell .. " ended without printing it.\n\n" .. result.stderr, advice)
end

local function has_hiroen(path)
	local argv = { "/bin/sh", "-c", "command -v hiroen" }
	return must("run /bin/sh", rex.exec(argv, { env = { PATH = path } })).ok
end

-- The last PATH that hiroen was on. Kept, because startup files can take half a second.
local known_path

-- Looks for hiroen every time, so that installing or moving it needs no reload.
local function path_with_hiroen()
	if known_path and has_hiroen(known_path) then return known_path end
	local shell = os.getenv("SHELL")
	local path, reason = shell_path(shell)
	if not path then return nil, reason end
	if not has_hiroen(path) then
		return because("hiroen is not on the PATH that your shell sets", shell .. " -l -i",
			"Install it, then run the action again. Rex needs no reload.\n\n"
				.. "  https://github.com/mei28/hiroen#installation")
	end
	known_path = path
	return path
end

local function in_repository(dir, path)
	-- LC_ALL, because git translates its messages.
	local result, err = rex.exec({ "git", "-C", dir, "rev-parse", "--show-toplevel" },
		{ env = { PATH = path, LC_ALL = "C" } })
	if result and result.ok then return true end
	local message = err or result.stderr
	local shown_dir = dir:gsub("%c", "?")
	if message:find("not a git repository", 1, true) then
		return because("This folder is not in a git repository", shown_dir,
			"Run the action again from a pane whose folder is in one.")
	end
	return because("git failed in this folder", shown_dir .. "\n\n" .. message,
		"Fix what git reports, then run the action again.")
end

-- The folder and the PATH to start hiroen with, or nil and the reason why it cannot open.
local function place_to_open(block_id)
	local dir, no_folder = folder(block_id)
	if not dir then return nil, no_folder end
	local path, no_path = path_with_hiroen()
	if not path then return nil, no_path end
	local found, no_repository = in_repository(dir, path)
	if not found then return nil, no_repository end
	return { dir = dir, path = path }
end

local function toggle(ctx)
	-- rex.exec runs on this machine, so it would look for the folder on the wrong disk.
	if ctx.server then
		error("hiroen: this session is on " .. ctx.server
			.. ", and Toggle hiroen opens only folders on this computer", 0)
	end
	-- Before the folder is read, because the focused pane is often the float itself.
	local window_id, float = find_float(ctx.block_id)
	if float then
		must("close the floating pane", rex.call("block.close", { session_id = ctx.session_id, block_id = float }))
		return { closed = float }
	end
	local place, reason = place_to_open(ctx.block_id)
	-- Asking the shell takes a moment, and a second key press in that time runs this twice.
	local _, opened_meanwhile = find_float(ctx.block_id)
	if opened_meanwhile then return end
	if not place then
		open_float(window_id, SHOW_PAGE, reason)
		return { reason = reason }
	end
	open_float(window_id, START_HIROEN, place.path, place.dir)
	return { opened = place.dir }
end

function M.setup(opts)
	rex.action({
		name = "hiroen_toggle",
		title = "Toggle hiroen",
		description = "Show the git repository of the focused pane in a floating pane, or close it.",
		keywords = "git changes diff commits history branches worktrees",
		run = toggle,
	})
	if opts and opts.key then rex.bind(opts.key, "hiroen_toggle") end
end

return M
