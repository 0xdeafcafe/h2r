package main

// What a run never does unless it is asked to by name. A private ick still
// finds the person's own programs and accounts: `rush` and through it Claude
// or Codex, wherever they are installed, and a phone that was linked.

// Calls that start the game, or matches of it, as a process of ick's own.
var startsGame = map[string]bool{
	"game.start": true, "game.play": true, "playtest.run": true, "train.start": true, "train.watch": true,
	"play_check.start": true, "check.sweep": true,
}

// Calls that ask a model on somebody's account, or send something away.
// plan.generate is none of them: it works the plan out here.
var goesOut = map[string]bool{
	"assistant.send": true, "ai.ask": true, "ai.generate": true, "image.generate": true, "concept.generate": true,
	"look.generate": true, "make.picture.start": true, "make.code.ask": true, "hud.design.picture": true,
	"director.start": true, "codex.sign_in": true, "codex.sign_out": true, "live.sign_in": true, "live.sign_out": true,
	"package.share": true, "map.share": true, "tag.own.share": true, "forge.upload": true, "playlist.live.publish": true,
	"device.play": true, "device.files": true, "device.link": true, "device.signing": true,
}

// held says why a call is not made, or nothing when it may be.
func (o *Options) held(s *Step) string {
	switch {
	case s.Kind != "c":
	case startsGame[s.Method] && !o.ickGame:
		return "it would start a game from ick, and --ick-game was not given"
	case goesOut[s.Method] && !o.outside:
		return "it would use somebody's account or device, and --outside was not given"
	}
	return ""
}
