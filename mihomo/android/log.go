package main

import (
	"bufio"
	"bytes"
	"os"
	"runtime/debug"
	"sync"
	"time"

	"github.com/sirupsen/logrus"
)

const (
	logCap        = 2 << 20
	logKeep       = 1 << 20
	logBufSize    = 16 << 10
	logFlushDelay = 2 * time.Second
)

type cappedLog struct {
	mu    sync.Mutex
	path  string
	file  *os.File
	buf   *bufio.Writer
	size  int64
	timer *time.Timer
}

var engineLog *cappedLog

func openLog(path string) error {
	if engineLog != nil && engineLog.path == path {
		return nil
	}
	l := &cappedLog{path: path}
	if err := l.reopen(); err != nil {
		return err
	}
	old := engineLog
	engineLog = l
	logrus.SetOutput(l)
	if old != nil {
		old.mu.Lock()
		old.close()
		old.mu.Unlock()
	}
	if crash, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o600); err == nil {
		_ = debug.SetCrashOutput(crash, debug.CrashOptions{})
		_ = crash.Close()
	}
	return nil
}

func (l *cappedLog) reopen() error {
	f, err := os.OpenFile(l.path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o600)
	if err != nil {
		return err
	}
	info, err := f.Stat()
	if err != nil {
		_ = f.Close()
		return err
	}
	l.file, l.buf, l.size = f, bufio.NewWriterSize(f, logBufSize), info.Size()
	return nil
}

func (l *cappedLog) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.size+int64(len(p)) > logCap {
		l.trim()
	}
	if l.buf == nil {
		return len(p), nil
	}
	n, err := l.buf.Write(p)
	l.size += int64(n)
	if bytes.Contains(p, []byte("level=error")) || bytes.Contains(p, []byte("level=fatal")) || bytes.Contains(p, []byte("level=warning")) {
		_ = l.buf.Flush()
		if l.timer != nil {
			l.timer.Stop()
			l.timer = nil
		}
	} else if l.timer == nil {
		l.timer = time.AfterFunc(logFlushDelay, l.flushAsync)
	}
	return n, err
}

func (l *cappedLog) flushAsync() {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.timer = nil
	if l.buf != nil {
		_ = l.buf.Flush()
	}
}

func (l *cappedLog) trim() {
	if l.buf != nil {
		_ = l.buf.Flush()
	}
	data, _ := os.ReadFile(l.path)
	if len(data) > logKeep {
		data = data[len(data)-logKeep:]
		if i := bytes.IndexByte(data, '\n'); i >= 0 {
			data = data[i+1:]
		}
	}
	l.close()
	_ = os.WriteFile(l.path, data, 0o600)
	_ = l.reopen()
}

func (l *cappedLog) close() {
	if l.timer != nil {
		l.timer.Stop()
		l.timer = nil
	}
	if l.buf != nil {
		_ = l.buf.Flush()
		l.buf = nil
	}
	if l.file != nil {
		_ = l.file.Close()
		l.file = nil
	}
}
