"""Offline builder, run with the M60-D1's CPython 2.7 in an isolated lab.

Use only the two verified modules from this release. Never import or execute
the SmartCast application while building. The host verifies the full input
file and the expected lengths before packaging the two results.
"""

import _sha256
import marshal
import sys


Code = type((lambda: None).func_code)


def copy_code(c, constants, instructions=None):
    # In the shipping modules every function stores a new copy of its
    # source path. Python 2's marshal format can reference the same string.
    return Code(c.co_argcount, c.co_nlocals, c.co_stacksize, c.co_flags,
                c.co_code if instructions is None else instructions,
                constants, c.co_names, c.co_varnames,
                intern(c.co_filename), c.co_name, c.co_firstlineno,
                c.co_lnotab, c.co_freevars, c.co_cellvars)


def connected_wait(c):
    """Keep a connected client's newly queued events out of the discard loop."""
    # Two POP_JUMP_IF_FALSE instructions both enter the no-client path.
    # The first tests for clients. The second tests for queued work. If a
    # connected queue is empty, go straight to preparing the socket wait.
    # Enqueues racing that snapshot now wake the listener on the next pass.
    no_clients, no_work = 30, 46
    discard, prepare_writers = 102, 137
    branch = chr(114) + chr(discard) + b'\0'
    code = c.co_code
    if (c.co_name != 'serveforever' or c.co_firstlineno != 665
            or c.co_names[2:6] != ('connections', 'settings', 'Q', 'empty')
            or code[no_clients:no_clients + 3] != branch
            or code[no_work:no_work + 3] != branch
            or code[prepare_writers:prepare_writers + 3] != b'g\0\0'):
        raise ValueError('unexpected queue guard')
    changed = code[:no_work + 1] + chr(prepare_writers) + code[no_work + 2:]
    return copy_code(c, c.co_consts, changed)


def rebuild(name, digest, source, target, methods):
    with open('/lab/' + name + '.pycdata', 'rb') as f:
        data = f.read()
    if _sha256.sha256(data).hexdigest() != digest:
        raise ValueError('unexpected stock module ' + name)
    root = marshal.loads(data)
    with open('/src/' + source, 'rb') as f:
        fixes = compile(f.read(), root.co_filename, 'exec', 0, True)
    replacements = dict((c.co_name, c) for c in fixes.co_consts if type(c) is Code)
    if set(replacements) != set(methods):
        raise ValueError('unexpected method list')

    def walk(c, owner=None, original=None):
        if original is not None and c.co_name == 'original':
            return connected_wait(original)
        if owner == target and c.co_name in methods:
            if (c.co_firstlineno != methods[c.co_name] or c.co_freevars
                    or c.co_argcount != 1):
                raise ValueError('unexpected method signature')
            old = walk(c)
            c = replacements.pop(c.co_name)
            if (c.co_argcount != 1 or c.co_varnames[0] != 'self' or c.co_freevars
                    or c.co_flags & 12):
                raise ValueError('unexpected replacement signature')
            original = old
        return copy_code(c, tuple(walk(k, c.co_name, original) if type(k) is Code
                                  else k for k in c.co_consts))

    result = walk(root)
    if replacements:
        raise ValueError('missing methods')
    packed = marshal.dumps(result, 2)
    print("%s %d -> %d bytes" % (name, len(data), len(packed)))
    if len(packed) > len(data):
        raise ValueError('module no longer fits')
    padded = packed.ljust(len(data), b'\0')
    if marshal.dumps(marshal.loads(padded), 2) != packed:
        raise ValueError('marshal round trip failed')
    with open('/out/' + name + '.pycdata', 'wb') as f:
        f.write(padded)


if sys.version_info[:3] != (2, 7, 10):
    raise ValueError('expected target CPython 2.7.10')
rebuild('workers', '07f71f6f6d60ca5c14532fd6aa575501bb8a3d90660f053ab5984ce13a80738b',
        'worker.py', 'EventConsumer', {'stop': 117, '_dispatch': 140})
rebuild('websocket', 'ae13ba5cdda2d1a840749463543c8a680726da076d37913c334fd6af27a8a1cc',
        'listener.py', 'RESTWebSocketServer', {'serveforever': 665})
