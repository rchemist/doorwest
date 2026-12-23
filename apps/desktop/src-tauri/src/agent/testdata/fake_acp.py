# Fake ACP agent over stdio for rpc_tests.rs. One scripted turn: stream text, run one MCP tool
# (asking permission), ask a form question, then end. Echoes what the client answered.
import json
import os
import sys
import urllib.request

# FAKE_AUTO_ALLOW: act like a CLI whose user settings auto-allow MCP tools.
AUTO = os.environ.get("FAKE_AUTO_ALLOW") == "1"
server = {}


def send(message):
    message["jsonrpc"] = "2.0"
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def read():
    line = sys.stdin.readline()
    if not line:
        sys.exit(0)
    return json.loads(line)


def update(body):
    send({"method": "session/update", "params": {"sessionId": "s1", "update": body}})


def say(text):
    update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})


def ask(request_id, method, params):
    send({"id": request_id, "method": method, "params": params})
    while True:
        answer = read()
        if answer.get("id") == request_id:
            return answer.get("result")


def mcp(arguments):
    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "open_documents", "arguments": arguments}}
    headers = {h["name"]: h["value"] for h in server["headers"]}
    headers["content-type"] = "application/json"
    request = urllib.request.Request(server["url"], json.dumps(body).encode(), headers)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=30) as response:
        return json.load(response)["result"].get("isError", False)


def overwrite():
    path = "/x/a.hwpx"
    arguments = {"action": "save_as", "path": path, "overwrite": True}
    options = [{"optionId": "once", "kind": "allow_once"}, {"optionId": "no", "kind": "reject_once"}]
    # 1: without asking. 2: asking first, then calling.
    first = mcp(arguments)
    tool = call("c9", "open_documents", arguments)
    ask(103, "session/request_permission", {"sessionId": "s1", "toolCall": tool, "options": options})
    second = mcp(arguments)
    say(json.dumps([first, second]))


def call(call_id, tool, arguments):
    return {
        "sessionUpdate": "tool_call",
        "toolCallId": call_id,
        "kind": "execute",
        "title": "MCP Tool " + tool,
        "status": "in_progress",
        "rawInput": {"ServerName": "doorwest", "ToolName": tool, "Arguments": arguments},
    }


while True:
    message = read()
    method, request_id = message.get("method"), message.get("id")
    if method == "initialize":
        send({"id": request_id, "result": {"protocolVersion": 1, "agentCapabilities": {
            "loadSession": os.environ.get("FAKE_LOAD") == "1",
            "mcpCapabilities": {"http": True}}}})
    elif method == "session/load":
        assert message["params"]["sessionId"] == "old"
        # History is replayed while loading; the client must not show it again.
        say("earlier answer")
        send({"id": request_id, "result": {}})
    elif method == "session/new":
        server.update(message["params"]["mcpServers"][0])
        assert server["name"] == "doorwest" and server["headers"][0]["value"] == "Bearer " + os.environ.get("FAKE_TOKEN", "tok")
        send({"id": request_id, "result": {"sessionId": "s1", "modes": {
            "currentModeId": "default", "availableModes": [{"id": "default"}]}}})
    elif method == "session/set_mode":
        send({"id": request_id, "result": {}})
    elif method == "session/prompt" and AUTO:
        overwrite()
        send({"id": request_id, "result": {"stopReason": "end_turn"}})
    elif method == "session/prompt":
        say("Hel")
        say("lo")
        options = [{"optionId": "a", "kind": "allow_always"}, {"optionId": "once", "kind": "allow_once"},
                   {"optionId": "no", "kind": "reject_once"}]
        write = call("c1", "doc_write", {"docId": "d1", "blocks": [1, 2]})
        update(write)
        first = ask(100, "session/request_permission", {"sessionId": "s1", "toolCall": write, "options": options})
        update({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed",
                "rawOutput": "written\n" + json.dumps({"applied": True, "changeSeqBefore": 1, "changeSeqAfter": 2})})
        opened = call("c2", "open_documents", {"action": "open", "path": "/x/a.hwpx"})
        update(opened)
        second = ask(101, "session/request_permission", {"sessionId": "s1", "toolCall": opened, "options": options})
        update({"sessionUpdate": "tool_call_update", "toolCallId": "c2", "status": "failed"})
        third = ask(102, "elicitation/create", {"sessionId": "s1", "mode": "form", "message": "Pick", "requestedSchema": {
            "type": "object", "properties": {"size": {"type": "string", "title": "Paper size",
            "oneOf": [{"const": "a4", "title": "A4 paper"}]}}}})
        say(json.dumps([first, second, third], sort_keys=True))
        send({"id": request_id, "result": {"stopReason": "end_turn"}})
