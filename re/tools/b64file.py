#!/usr/bin/env python3
"""Extract the base64 payload from a saved DOSBox-MCP mem_read result into a binary file.
usage: b64file.py RESULT.txt OUT.bin"""
import sys, json, base64, re
t = open(sys.argv[1]).read()
try:
    j = json.loads(t)
    if isinstance(j, list): j = json.loads(j[0]['text'])
    d = j.get('data')
except Exception:
    d = max(re.findall(r'[A-Za-z0-9+/=]{100,}', t), key=len)
open(sys.argv[2], 'wb').write(base64.b64decode(d))
print(len(base64.b64decode(d)))
