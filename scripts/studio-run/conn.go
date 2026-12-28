package main

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"time"
)

// A Conn is the one connection kept to a program that answers JSON-RPC
// lines on a local socket: ick or the game.
type Conn struct {
	c     net.Conn
	lines *bufio.Reader
	id    int64
	doing string // what it last said it was busy with
}

type rpcError struct {
	Code    int64  `json:"code"`
	Message string `json:"message"`
	Data    any    `json:"data"`
}

func (e *rpcError) Error() string { return e.Message }

// errSlow: no answer inside the step's own limit. The connection stays; a
// late answer is passed over by the next call.
var errSlow = errors.New("no answer inside its limit")

// errGone: the program closed the connection, so it ended.
var errGone = errors.New("the connection closed")

func dial(socket string) (*Conn, error) {
	c, err := net.Dial("unix", socket)
	if err != nil {
		return nil, err
	}
	return &Conn{c: c, lines: bufio.NewReaderSize(c, 1<<20)}, nil
}

func (c *Conn) call(method string, params json.RawMessage, limit time.Duration) (any, error) {
	c.id++
	c.doing = ""
	line, err := json.Marshal(map[string]any{"jsonrpc": "2.0", "id": c.id, "method": method, "params": params, "progress": true})
	if err != nil {
		return nil, err
	}
	end := time.Now().Add(limit)
	c.c.SetDeadline(end)
	if _, err := c.c.Write(append(line, '\n')); err != nil {
		return nil, c.lost(err)
	}
	var kept []byte
	for {
		part, err := c.lines.ReadSlice('\n')
		kept = append(kept, part...)
		if errors.Is(err, bufio.ErrBufferFull) {
			continue
		}
		if err != nil {
			if slow(err) && len(kept) > 0 {
				// Half a line is in: nothing after it could be read.
				return nil, fmt.Errorf("%w: half an answer", errGone)
			}
			return nil, c.lost(err)
		}
		var got struct {
			ID     *int64    `json:"id"`
			Method string    `json:"method"`
			Result any       `json:"result"`
			Error  *rpcError `json:"error"`
			Params struct {
				Doing string `json:"doing"`
			} `json:"params"`
		}
		if err := json.Unmarshal(kept, &got); err != nil {
			return nil, fmt.Errorf("not an answer: %s", short(string(kept), 200))
		}
		kept = kept[:0]
		switch {
		case got.Method != "":
			c.doing = got.Params.Doing
		case got.ID != nil && *got.ID < c.id:
		case got.Error != nil:
			return nil, got.Error
		default:
			return got.Result, nil
		}
	}
}

func slow(err error) bool {
	var t net.Error
	return errors.As(err, &t) && t.Timeout()
}

func (c *Conn) lost(err error) error {
	if slow(err) {
		if c.doing != "" {
			return fmt.Errorf("%w; it said it was %s", errSlow, c.doing)
		}
		return errSlow
	}
	if errors.Is(err, io.EOF) {
		return errGone
	}
	return fmt.Errorf("%w: %v", errGone, err)
}
