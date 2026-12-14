package main

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"strings"
	"time"
)

const rpcTimeout = 120 * time.Second

// Call is one JSON-RPC call to a game or editor: the result object.
type Call func(method string, params map[string]any) (map[string]any, error)

// rpcConn is a line-delimited JSON-RPC 2.0 connection to an agent socket.
type rpcConn struct {
	conn   net.Conn
	reader *bufio.Reader
	seq    int
}

// dialAgent connects to a unix socket path, or tcp://host:port.
func dialAgent(endpoint string) (*rpcConn, error) {
	var c net.Conn
	var err error
	if strings.HasPrefix(endpoint, "tcp://") {
		u, perr := url.Parse(endpoint)
		if perr != nil {
			return nil, perr
		}
		c, err = net.DialTimeout("tcp", u.Host, rpcTimeout)
	} else {
		c, err = net.DialTimeout("unix", endpoint, rpcTimeout)
	}
	if err != nil {
		return nil, err
	}
	return &rpcConn{conn: c, reader: bufio.NewReaderSize(c, 1<<20)}, nil
}

func (r *rpcConn) Close() error { return r.conn.Close() }

// read is the next line, decoded. A reply carrying `error` is an error.
func (r *rpcConn) read() (map[string]any, error) {
	r.conn.SetReadDeadline(time.Now().Add(rpcTimeout))
	line, err := r.reader.ReadBytes('\n')
	if len(line) == 0 && err != nil {
		if errors.Is(err, io.EOF) {
			return nil, errors.New("Game disconnected")
		}
		return nil, err
	}
	var resp map[string]any
	if err := json.Unmarshal(line, &resp); err != nil {
		return nil, err
	}
	if e, bad := resp["error"]; bad {
		return resp, errors.New(rpcErrorText(e))
	}
	return resp, nil
}

func rpcErrorText(e any) string {
	if s, ok := e.(string); ok {
		return s
	}
	b, _ := json.Marshal(e)
	return string(b)
}

func (r *rpcConn) send(method string, params map[string]any) (int, error) {
	r.seq++
	if params == nil {
		params = map[string]any{}
	}
	b, err := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": r.seq, "method": method, "params": params})
	if err != nil {
		return 0, err
	}
	r.conn.SetWriteDeadline(time.Now().Add(rpcTimeout))
	_, err = r.conn.Write(append(b, '\n'))
	return r.seq, err
}

func resultObject(resp map[string]any) map[string]any {
	if m, ok := resp["result"].(map[string]any); ok {
		return m
	}
	return map[string]any{}
}

// Call sends a request and skips events until its reply arrives.
func (r *rpcConn) Call(method string, params map[string]any) (map[string]any, error) {
	id, err := r.send(method, params)
	if err != nil {
		return nil, err
	}
	for {
		resp, err := r.read()
		if err != nil {
			return nil, err
		}
		if n, ok := resp["id"].(float64); ok && int(n) == id {
			return resultObject(resp), nil
		}
	}
}

// CallStrict expects the very next line to be the reply.
func (r *rpcConn) CallStrict(method string, params map[string]any) (map[string]any, error) {
	id, err := r.send(method, params)
	if err != nil {
		return nil, err
	}
	resp, err := r.read()
	if err != nil {
		if len(resp) > 0 {
			return nil, fmt.Errorf("%s: %w", method, err)
		}
		return nil, fmt.Errorf("%s: socket closed", method)
	}
	if n, ok := resp["id"].(float64); !ok || int(n) != id {
		return nil, fmt.Errorf("%s: unexpected reply id", method)
	}
	return resultObject(resp), nil
}

// Small accessors over decoded JSON.

func num(v any) float64 {
	f, _ := v.(float64)
	return f
}

func integer(v any) int64 { return int64(num(v)) }

func at(m map[string]any, path ...string) any {
	var v any = m
	for _, k := range path {
		v = obj(v)[k]
	}
	return v
}
