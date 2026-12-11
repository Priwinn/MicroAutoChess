using Avalonia;
using Avalonia.Controls;
using Avalonia.Media.Imaging;
using Avalonia.Platform;
using Avalonia.Threading;
using MicroAutoChess.AvaloniaApp;
using MicroAutoChess.Core;
using MicroAutoChess.Core.Items;
using SkiaSharp;
using System;
using System.Collections.Generic;
using System.Linq;
using System.Runtime.InteropServices;

namespace MicroAutoChess.PvPApp
{
    public partial class PlayerWindow : Window, IPlayerView
    {
        private readonly PvPOrchestrator _orchestrator;
        private readonly int _playerId;

        private Avalonia.Controls.Image _image;
        private PvPGameManager _manager;
        private Board _myBoard;
        private Player _myPlayer;
        private SkiaBoardVisualizer _skiaVisualizer;
        private System.Timers.Timer _renderTimer;
        private int _lastMouseX;
        private int _lastMouseY;
        private List<(UnitType ut, int? cost)> _shopSpecs;
        private bool _gameOver;

        // When the player releases a dragged unit, the move is enqueued and
        // only applied on the next preparation tick. If we clear drag state
        // immediately, the unit reappears at its original position for a few
        // frames. We keep the drag overlay active until the unit's Position
        // matches the intended target.
        private bool _pendingMoveOverlay;
        private Unit? _pendingMoveUnit;
        private (int, int)? _pendingMoveTo;
        private SkiaBoardVisualizer? _pendingMoveVisualizer;
        private DateTime _pendingMoveStartedAt;
        private readonly TimeSpan _pendingMoveTimeout = TimeSpan.FromMilliseconds(300);

        // During combat, we may render a different board (the host's board)
        private Board? _combatBoard;
        private SkiaBoardVisualizer? _combatVisualizer;

        // Player inspection: view another player's board
        private int? _inspectedPlayerId;
        private Board? _inspectedBoard;
        private SkiaBoardVisualizer? _inspectedVisualizer;

        // Required by XAML loader; not used at runtime.
        public PlayerWindow() : this(null!, 0) { }

        public PlayerWindow(PvPOrchestrator orchestrator, int playerId)
        {
            InitializeComponent();
            _orchestrator = orchestrator;
            _playerId = playerId;
            _manager = orchestrator.Manager;
            _myBoard = _manager.GetBoard(playerId);
            _myPlayer = _manager.GetPlayer(playerId);

            _image = this.FindControl<Image>("RenderImage")!;
            _shopSpecs = new List<(UnitType, int?)>();

            Title = $"MicroAutoChess - PvP (Player {playerId})";
            WindowState = WindowState.FullScreen;
            Opened += OnOpened;
        }

        private void OnOpened(object? sender, EventArgs e)
        {
            var bounds = this.ClientSize;
            int w = Math.Max(1, (int)bounds.Width);
            int h = Math.Max(1, (int)bounds.Height);
            int baseCell = Math.Max(20, (int)(Math.Min(w, h) * 0.03));

            _skiaVisualizer = new SkiaBoardVisualizer(
                _myBoard, renderFps: 30, cellRadius: baseCell,
                margin: 16, windowWidth: w, windowHeight: h);
            _skiaVisualizer.ViewerTeam = _myPlayer.team;

            UpdateShopSpecs();

            // Mouse tracking
            _image.PointerMoved += (s, ev) =>
            {
                if (_pendingMoveOverlay) return;
                var pt = ev.GetPosition(_image);
                _lastMouseX = Math.Max(0, (int)pt.X);
                _lastMouseY = Math.Max(0, (int)pt.Y);
                var viz = ActiveVisualizer;
                if (viz.IsDragging) viz.UpdateDragHover(_lastMouseX, _lastMouseY);
            };

            _image.PointerPressed += OnPointerPressed;
            _image.PointerReleased += OnPointerReleased;

            _renderTimer = new System.Timers.Timer(16); // ~60 FPS render
            _renderTimer.Elapsed += (s, ev) => Dispatcher.UIThread.Post(() => RenderFrame());
            _renderTimer.Start();
        }

        /// <summary>The visualizer to use for the current phase.</summary>
        private SkiaBoardVisualizer ActiveVisualizer =>
            _inspectedVisualizer ?? _combatVisualizer ?? _skiaVisualizer;

        /// <summary>The board to render for the current phase.</summary>
        private Board ActiveBoard =>
            _inspectedBoard ?? _combatBoard ?? _myBoard;

        // =====================================================================
        // Phase lifecycle (called by HumanPlayer via orchestrator)
        // =====================================================================

        public void OnPreparationPhase()
        {
            // Preserve damage data from combat visualizer before clearing references
            if (_combatVisualizer != null)
            {
                foreach (var kv in _combatVisualizer.DamageDone) _skiaVisualizer.DamageDone[kv.Key] = kv.Value;
                foreach (var kv in _combatVisualizer.DamageTaken) _skiaVisualizer.DamageTaken[kv.Key] = kv.Value;
                foreach (var kv in _combatVisualizer.DamageMitigated) _skiaVisualizer.DamageMitigated[kv.Key] = kv.Value;
                foreach (var kv in _combatVisualizer.UnitInfo) _skiaVisualizer.UnitInfo[kv.Key] = kv.Value;
            }
            // Switch back to own board
            _combatBoard = null;
            _combatVisualizer = null;
            // Clear inspection when returning to preparation
            _inspectedPlayerId = null;
            _inspectedBoard = null;
            _inspectedVisualizer = null;
            // Clear pinned tooltip (unit refs may be stale)
            _skiaVisualizer.ClearPinnedTooltip();
            UpdateShopSpecs();
        }

        public void OnCombatPhase()
        {
            // Clear inspection and tooltip when combat starts (board state changes)
            _inspectedPlayerId = null;
            _inspectedBoard = null;
            _inspectedVisualizer = null;
            _skiaVisualizer.ClearPinnedTooltip();

            // Determine which board hosts our combat
            var hostId = _manager.GetCombatHostForPlayer(_playerId);
            if (hostId.HasValue && hostId.Value != _playerId)
            {
                // We're the non-host — view the host's board
                _combatBoard = _manager.GetBoard(hostId.Value);
                var bounds = this.ClientSize;
                int w = Math.Max(1, (int)bounds.Width);
                int h = Math.Max(1, (int)bounds.Height);
                int baseCell = Math.Max(20, (int)(Math.Min(w, h) * 0.03));
                _combatVisualizer = new SkiaBoardVisualizer(
                    _combatBoard, renderFps: 30, cellRadius: baseCell,
                    margin: 16, windowWidth: w, windowHeight: h);
                // Determine our combat team from the board (may differ from original team)
                if (_combatBoard.Players.ContainsKey(Team.TEAM_1)
                    && _combatBoard.Players[Team.TEAM_1].PlayerId == _playerId)
                    _combatVisualizer.ViewerTeam = Team.TEAM_1;
                else if (_combatBoard.Players.ContainsKey(Team.TEAM_2)
                    && _combatBoard.Players[Team.TEAM_2].PlayerId == _playerId)
                    _combatVisualizer.ViewerTeam = Team.TEAM_2;
                else
                    _combatVisualizer.ViewerTeam = _myPlayer.team;
            }
            else
            {
                // We're the host — use our own board
                _combatBoard = null;
                _combatVisualizer = null;
            }
        }

        public void OnGameOver(int? winnerId)
        {
            _gameOver = true;
            _combatBoard = null;
            _combatVisualizer = null;
        }

        // =====================================================================
        // Input handling
        // =====================================================================

        private void OnPointerPressed(object? s, Avalonia.Input.PointerPressedEventArgs ev)
        {
            if (_pendingMoveOverlay) return;
            var pt = ev.GetPosition(_image);
            int mx = Math.Max(0, (int)pt.X);
            int my = Math.Max(0, (int)pt.Y);
            var viz = ActiveVisualizer;

            // Right-click: pin unit tooltip
            var currentPoint = ev.GetCurrentPoint(_image);
            if (currentPoint.Properties.IsRightButtonPressed)
            {
                viz.TryPinTooltip(mx, my);
                ev.Pointer.Capture(null);
                return;
            }

            // Left-click while tooltip is pinned: close tooltip, does not consume click
            if (viz.HasPinnedTooltip)
            {
                viz.ClearPinnedTooltip();
                // ev.Pointer.Capture(null);
                // return;
            }

            var pauseRect = viz.GetPauseButtonRect();
            var speedUpRect = viz.GetSpeedUpRect();
            var speedDownRect = viz.GetSpeedDownRect();

            // Player list panel clicks (inspect other players' boards)
            {
                // Damage meter tab clicks
                int tabHit = viz.HitTestMeterTab(mx, my);
                if (tabHit >= 0)
                {
                    viz.ActiveMeterTab = tabHit;
                    ev.Pointer.Capture(null);
                    return;
                }

                var playerList = BuildPlayerList();
                for (int i = 0; i < playerList.Count; i++)
                {
                    var rect = _skiaVisualizer.GetPlayerEntryRect(i, playerList.Count);
                    if (mx >= rect.Left && mx <= rect.Right && my >= rect.Top && my <= rect.Bottom)
                    {
                        var entry = playerList[i];
                        if (entry.IsMe)
                        {
                            // Click on self → clear inspection
                            _inspectedPlayerId = null;
                            _inspectedBoard = null;
                            _inspectedVisualizer = null;
                        }
                        else
                        {
                            // Click on another player → inspect their board
                            _inspectedPlayerId = entry.PlayerId;
                            var bounds = this.ClientSize;
                            int w = Math.Max(1, (int)bounds.Width);
                            int h = Math.Max(1, (int)bounds.Height);
                            int baseCell = Math.Max(20, (int)(Math.Min(w, h) * 0.03));

                            // During combat, view the inspected player's combat host board
                            if (_manager.Phase == PvPGamePhase.COMBAT)
                            {
                                var inspectedHostId = _manager.GetCombatHostForPlayer(entry.PlayerId);
                                _inspectedBoard = inspectedHostId.HasValue
                                    ? _manager.GetBoard(inspectedHostId.Value)
                                    : _manager.GetBoard(entry.PlayerId);
                            }
                            else
                            {
                                _inspectedBoard = _manager.GetBoard(entry.PlayerId);
                            }

                            _inspectedVisualizer = new SkiaBoardVisualizer(
                                _inspectedBoard, renderFps: 30, cellRadius: baseCell,
                                margin: 16, windowWidth: w, windowHeight: h);
                            // Determine the inspected player's team on the viewed board.
                            // During combat, they may have been reassigned to a different team.
                            Team inspectedTeam;
                            if (_manager.Phase == PvPGamePhase.COMBAT
                                && _inspectedBoard.Players.ContainsKey(Team.TEAM_1)
                                && _inspectedBoard.Players[Team.TEAM_1].PlayerId == entry.PlayerId)
                            {
                                inspectedTeam = Team.TEAM_1;
                            }
                            else if (_manager.Phase == PvPGamePhase.COMBAT
                                && _inspectedBoard.Players.ContainsKey(Team.TEAM_2)
                                && _inspectedBoard.Players[Team.TEAM_2].PlayerId == entry.PlayerId)
                            {
                                inspectedTeam = Team.TEAM_2;
                            }
                            else
                            {
                                inspectedTeam = _manager.GetPlayer(entry.PlayerId).team;
                            }
                            // Show the inspected player as red/top (enemy perspective):
                            // set ViewerTeam to the OPPOSITE of the inspected player's team
                            _inspectedVisualizer.ViewerTeam = inspectedTeam == Team.TEAM_1 ? Team.TEAM_2 : Team.TEAM_1;
                            // Swap team colors so the inspected player always renders as red
                            var otherTeam = inspectedTeam == Team.TEAM_1 ? Team.TEAM_2 : Team.TEAM_1;
                            _inspectedVisualizer.TeamColors[inspectedTeam] = new SKColor(220, 100, 100); // red
                            _inspectedVisualizer.TeamColors[otherTeam] = new SKColor(60, 140, 220);     // blue
                        }
                        ev.Pointer.Capture(null);
                        return;
                    }
                }
            }

            // Shop button clicks → BUY_UNIT
            if (_manager.Phase == PvPGamePhase.PREPARATION && _shopSpecs != null)
            {
                // Buy XP button
                var buyXpRect = viz.GetBuyXpButtonRect(_shopSpecs.Count);
                if (mx >= buyXpRect.Left && mx <= buyXpRect.Right && my >= buyXpRect.Top && my <= buyXpRect.Bottom)
                {
                    var buyXpAction = new PlayerAction(_playerId, PlayerActionType.BUY_EXPERIENCE);
                    _manager.EnqueueAction(buyXpAction);
                    ev.Pointer.Capture(null);
                    return;
                }

                // Reroll button
                var rerollRect = viz.GetRerollButtonRect(_shopSpecs.Count);
                if (mx >= rerollRect.Left && mx <= rerollRect.Right && my >= rerollRect.Top && my <= rerollRect.Bottom)
                {
                    var rerollAction = new PlayerAction(_playerId, PlayerActionType.REROLL_SHOP);
                    _manager.EnqueueAction(rerollAction);
                    UpdateShopSpecs();
                    ev.Pointer.Capture(null);
                    return;
                }

                // Item inventory tab toggle
                if (viz.TryToggleItemTab(mx, my))
                {
                    ev.Pointer.Capture(null);
                    return;
                }

                // Item inventory clicks (when panel is open)
                if (viz.TrySelectItem(mx, my, _myPlayer))
                {
                    ev.Pointer.Capture(null);
                    return;
                }

                // If an item is selected, try equipping it on a clicked unit
                if (viz.SelectedItemIndex >= 0)
                {
                    var equipResult = viz.TryEquipItemOnUnit(mx, my, _myPlayer, _manager.Params.MaxItemSlots);
                    if (equipResult.HasValue)
                    {
                        var (item, unit) = equipResult.Value;
                        var equipAction = new PlayerAction(_playerId, PlayerActionType.EQUIP_ITEM)
                        {
                            EquipItem = item,
                            EquipTargetUnit = unit
                        };
                        _manager.EnqueueAction(equipAction);
                        viz.SelectedItemIndex = -1;
                        ev.Pointer.Capture(null);
                        return;
                    }
                }

                int total = _shopSpecs.Count;
                for (int i = 0; i < total; i++)
                {
                    var r = viz.GetSpawnButtonRect(i, total: total);
                    if (mx >= r.Left && mx <= r.Right && my >= r.Top && my <= r.Bottom)
                    {
                        var buyAction = new PlayerAction(_playerId, PlayerActionType.BUY_UNIT) { ShopIndex = i };
                        _manager.EnqueueAction(buyAction);
                        UpdateShopSpecs();
                        ev.Pointer.Capture(null);
                        return;
                    }
                }
            }

            // Speed up
            if (mx >= speedUpRect.Left && mx <= speedUpRect.Right &&
                my >= speedUpRect.Top && my <= speedUpRect.Bottom)
            {
                _orchestrator.EngineFps = _orchestrator.EngineFps * 2.0;
                ev.Pointer.Capture(null);
                return;
            }

            // Speed down
            if (mx >= speedDownRect.Left && mx <= speedDownRect.Right &&
                my >= speedDownRect.Top && my <= speedDownRect.Bottom)
            {
                _orchestrator.EngineFps = _orchestrator.EngineFps * 0.5;
                ev.Pointer.Capture(null);
                return;
            }

            // Pause/Start button
            if (mx >= pauseRect.Left && mx <= pauseRect.Right &&
                my >= pauseRect.Top && my <= pauseRect.Bottom)
            {
                if (_manager.Phase == PvPGamePhase.PREPARATION)
                {
                    // Clear damage meters and tooltip when starting new combat
                    viz.DamageDone.Clear();
                    viz.DamageTaken.Clear();
                    viz.DamageMitigated.Clear();
                    viz.UnitInfo.Clear();
                    viz.ClearPinnedTooltip();
                    _orchestrator.RequestBeginCombat();
                }
                ev.Pointer.Capture(null);
                return;
            }

            // Drag during PREPARATION
            if (_manager.Phase == PvPGamePhase.PREPARATION)
            {
                bool began = viz.BeginDragAt(mx, my);
                if (began) { ev.Pointer.Capture(null); return; }
            }
        }

        private void OnPointerReleased(object? s, Avalonia.Input.PointerReleasedEventArgs ev)
        {
            if (_pendingMoveOverlay) return;
            var pt = ev.GetPosition(_image);
            int mx = Math.Max(0, (int)pt.X);
            int my = Math.Max(0, (int)pt.Y);
            var viz = ActiveVisualizer;

            if (viz.IsDragging)
            {
                int total = _shopSpecs?.Count ?? 5;
                try
                {
                    var sellResult = TrySellDraggedUnit(mx, my, total);
                    if (!sellResult) EndDragAt(mx, my);
                }
                catch
                {
                    EndDragAt(mx, my);
                }
                ev.Pointer.Capture(null);
            }
        }

        private bool TrySellDraggedUnit(int mouseX, int mouseY, int spawnTotal = 5)
        {
            var viz = ActiveVisualizer;
            var dragged = viz.DraggedUnit;
            var dragFrom = viz.DragFrom;
            if (dragged == null || !dragFrom.HasValue) return false;
            if (!viz.IsMouseOverShop(mouseX, mouseY, spawnTotal)) return false;

            viz.ClearDragState();

            var sellAction = new PlayerAction(_playerId, PlayerActionType.SELL_UNIT) { TargetUnit = dragged };
            _manager.EnqueueAction(sellAction);
            UpdateShopSpecs();
            return true;
        }

        private bool EndDragAt(int mouseX, int mouseY)
        {
            var viz = ActiveVisualizer;
            var dragged = viz.DraggedUnit;
            var dragFrom = viz.DragFrom;
            if (dragged == null || !dragFrom.HasValue) return false;

            (int, int)? targetPos = viz.HitTestBoardCell(mouseX, mouseY);
            if (!targetPos.HasValue)
                targetPos = viz.HitTestBenchCell(mouseX, mouseY);

            bool moved = false;
            if (targetPos.HasValue)
            {
                // Bench→board at max units (and no swap target): show floating message instead
                if (dragFrom.Value.Item1 < 0 && targetPos.Value.Item1 >= 0
                    && _myPlayer.UnitsOnBoard.Count >= _myPlayer.MaxUnitsOnBoard
                    && _myBoard.Cells.TryGetValue(targetPos.Value, out var cell) && cell.Unit == null)
                {
                    var now = DateTime.UtcNow.Subtract(DateTime.UnixEpoch).TotalSeconds;
                    viz.FloatingTexts.Add(new object[] {
                        _lastMouseX, _lastMouseY - 20,
                        "Level up to increase your army size!",
                        now, 2.0, 0.0, -40.0, new int[] { 255, 200, 60 }
                    });
                }
                else
                {
                    // Validate move before enabling the pending overlay.
                    // This avoids cases where the board rejects the move
                    // (e.g. moving into the opponent half) but the UI would
                    // otherwise keep showing the overlay until the queued
                    // action is processed.
                    if (!CanPreviewMove(dragFrom.Value, targetPos.Value, viz))
                    {
                        viz.ClearDragState();
                        return false;
                    }

                    var moveAction = new PlayerAction(_playerId, PlayerActionType.MOVE_UNIT)
                    {
                        FromPosition = dragFrom.Value,
                        ToPosition = targetPos.Value
                    };

                    // Start the pending overlay and keep drag state alive until
                    // the manager applies the move.
                    _pendingMoveOverlay = true;
                    _pendingMoveUnit = dragged;
                    _pendingMoveTo = targetPos.Value;
                    _pendingMoveVisualizer = viz;
                    _pendingMoveStartedAt = DateTime.UtcNow;
                    LockMouseToCellCenter(viz, targetPos.Value);

                    _manager.EnqueueAction(moveAction);
                    moved = true;
                    return moved; // Do not clear drag state yet.
                }
            }

            viz.ClearDragState();
            return moved;
        }

        private bool CanPreviewMove((int, int) fromPos, (int, int) toPos, SkiaBoardVisualizer viz)
        {
            // Only preview moves that will actually be executed on our board.
            if (!ReferenceEquals(viz.Board, _myBoard)) return false;

            var board = _myBoard;
            var team = _myPlayer.team;

            if (fromPos == toPos) return false;

            // Bench coordinates are encoded as: (-1, benchIndex) for TEAM_1, (-2, benchIndex) for TEAM_2.
            if ((fromPos.Item1 == -1 || toPos.Item1 == -1) && team != Team.TEAM_1) return false;
            if ((fromPos.Item1 == -2 || toPos.Item1 == -2) && team != Team.TEAM_2) return false;

            // Board coordinates are only allowed in the player's own initial zone.
            var validBoardPositions = board.GetInitialPositions(team);
            if (fromPos.Item1 >= 0 && !validBoardPositions.Contains(fromPos)) return false;
            if (toPos.Item1 >= 0 && !validBoardPositions.Contains(toPos)) return false;

            // ---- bench → board
            if (fromPos.Item1 < 0 && toPos.Item1 >= 0)
            {
                if (fromPos.Item2 < 0 || fromPos.Item2 >= board.BenchSize) return false;
                var benchUnit = board.GetBenchUnit(team, fromPos.Item2);
                if (benchUnit == null) return false;

                if (!board.Cells.TryGetValue(toPos, out var toCell)) return false;
                var toUnit = toCell.Unit;
                if (toUnit != null && toUnit.Team != team) return false; // can't place onto enemy

                // If target is empty, ensure we're not exceeding max units on board.
                if (toUnit == null && _myPlayer.UnitsOnBoard.Count >= _myPlayer.MaxUnitsOnBoard)
                    return false;

                return true;
            }

            // ---- board → bench
            if (fromPos.Item1 >= 0 && toPos.Item1 < 0)
            {
                if (!board.Cells.TryGetValue(fromPos, out var fromCell)) return false;
                var fromUnit = fromCell.Unit;
                if (fromUnit == null || fromUnit.Team != team) return false;

                if (toPos.Item2 < 0 || toPos.Item2 >= board.BenchSize) return false;
                return true; // swap with an existing bench unit is allowed (same team)
            }

            // ---- board → board
            if (fromPos.Item1 >= 0 && toPos.Item1 >= 0)
            {
                if (!board.Cells.TryGetValue(fromPos, out var fromCell)) return false;
                if (!board.Cells.TryGetValue(toPos, out var toCell)) return false;
                var fromUnit = fromCell.Unit;
                if (fromUnit == null || fromUnit.Team != team) return false;

                var toUnit = toCell.Unit;
                if (toUnit != null && toUnit.Team != team) return false; // can't capture enemy
                return true;
            }

            // ---- bench → bench
            if (fromPos.Item1 < 0 && toPos.Item1 < 0)
            {
                if (fromPos.Item2 < 0 || fromPos.Item2 >= board.BenchSize) return false;
                if (toPos.Item2 < 0 || toPos.Item2 >= board.BenchSize) return false;

                var fromBenchUnit = board.GetBenchUnit(team, fromPos.Item2);
                if (fromBenchUnit == null) return false;

                var toBenchUnit = board.GetBenchUnit(team, toPos.Item2);
                if (toBenchUnit != null && toBenchUnit.Team != team) return false;
                return true;
            }

            return false;
        }

        private void LockMouseToCellCenter(SkiaBoardVisualizer viz, (int, int) pos)
        {
            // We draw the dragged unit at the passed mouse coords, so "locking"
            // the mouse to the intended destination makes the overlay appear
            // to snap directly into the destination cell/bench slot.
            if (pos.Item1 >= 0)
            {
                var cellPix = viz.CellPixel(pos);
                _lastMouseX = cellPix.Item1 + viz.LeftOffset + viz.Margin;
                _lastMouseY = cellPix.Item2 + viz.TopMargin + viz.CellRadius + 4;
                return;
            }

            // Bench: pos.Item1 is -1 (TEAM_1 top bench) or -2 (TEAM_2 bottom bench).
            var row = pos.Item1;
            var col = pos.Item2;
            if (row != -1 && row != -2) return;
            if (col < 0 || col >= viz.Board.BenchSize) return;

            int displayCol = viz.ViewerTeam == Team.TEAM_1 ? (viz.Board.BenchSize - 1 - col) : col;
            int centerX = (int)(displayCol * viz.CellRadius * 1.5 + viz.LeftOffset + viz.Margin);
            bool isTop = viz.ViewerTeam == Team.TEAM_1 ? (row == -2) : (row == -1);
            int centerY = isTop
                ? (viz.Margin + viz.CellRadius + 4)
                : (viz.TopMargin + (int)(1.5 * viz.CellRadius) + 4 + (int)(1.5 * viz.CellRadius * viz.Board.Height));

            _lastMouseX = Math.Max(0, centerX);
            _lastMouseY = Math.Max(0, centerY);
        }

        // =====================================================================
        // Rendering
        // =====================================================================

        private List<PlayerListEntry> BuildPlayerList()
        {
            var list = new List<PlayerListEntry>();
            foreach (var id in _manager.AllPlayerIds)
            {
                var p = _manager.GetPlayer(id);
                list.Add(new PlayerListEntry
                {
                    PlayerId = id,
                    Health = p.Health,
                    MaxHealth = _manager.Params.InitialPlayerHealth,
                    Level = p.Level,
                    IsAlive = _manager.IsPlayerAlive(id),
                    IsMe = id == _playerId,
                    CombatOutcome = _manager.Phase == PvPGamePhase.COMBAT
                        ? _manager.GetCombatOutcomeForPlayer(id) : null
                });
            }
            // Sort by health descending, then by player ID ascending
            list.Sort((a, b) =>
            {
                int cmp = b.Health.CompareTo(a.Health);
                return cmp != 0 ? cmp : a.PlayerId.CompareTo(b.PlayerId);
            });
            return list;
        }

        private void UpdateShopSpecs()
        {
            _shopSpecs.Clear();
            foreach (var unit in _myPlayer.ShopUnits)
            {
                if (unit != null)
                    _shopSpecs.Add((unit.UnitType, unit.GetCost()));
                else
                    _shopSpecs.Add((default, null));
            }
        }

        private void RenderFrame()
        {
            // Keep shop specs in sync with actual player state (actions are processed asynchronously)
            if (_manager.Phase == PvPGamePhase.PREPARATION)
                UpdateShopSpecs();

            // If we enqueued a MOVE_UNIT, wait until the unit position matches
            // the target before clearing drag state.
            if (_pendingMoveOverlay && _pendingMoveVisualizer != null)
            {
                bool done =
                    _pendingMoveUnit != null &&
                    _pendingMoveTo.HasValue &&
                    _pendingMoveUnit.Position.HasValue &&
                    _pendingMoveUnit.Position.Value.Equals(_pendingMoveTo.Value);

                bool timedOut = (DateTime.UtcNow - _pendingMoveStartedAt) > _pendingMoveTimeout;
                if (done || timedOut)
                {
                    _pendingMoveOverlay = false;
                    _pendingMoveUnit = null;
                    _pendingMoveTo = null;
                    _pendingMoveVisualizer.ClearDragState();
                    _pendingMoveVisualizer = null;
                }
            }

            var bounds = this.ClientSize;
            int w = Math.Max(1, (int)bounds.Width);
            int h = Math.Max(1, (int)bounds.Height);

            // Advance combat engines first, then read state (matches PvE pattern:
            // step → read FrameNumber → use fractional remainder for interpolation)
            float simProgress = _orchestrator.AdvanceCombat();

            var viz = ActiveVisualizer;

            // Get combat engine AFTER advancing so FrameNumber is current
            CombatEngine? engine = null;
            if (_manager.Phase == PvPGamePhase.COMBAT)
            {
                if (_inspectedPlayerId.HasValue)
                {
                    // When inspecting another player during combat, show their combat
                    var inspectedHostId = _manager.GetCombatHostForPlayer(_inspectedPlayerId.Value);
                    if (inspectedHostId.HasValue) engine = _manager.GetCombatEngine(inspectedHostId.Value);
                }
                else
                {
                    var hostId = _manager.GetCombatHostForPlayer(_playerId);
                    if (hostId.HasValue) engine = _manager.GetCombatEngine(hostId.Value);
                }
            }

            // Check if this player's own combat is already finished
            bool myCombatDone = false;
            if (_manager.Phase == PvPGamePhase.COMBAT)
            {
                var outcome = _manager.GetCombatOutcomeForPlayer(_playerId);
                if (outcome.HasValue)
                    myCombatDone = true;
            }

            // When inspecting another player, check if THAT combat is done
            bool viewedCombatDone;
            if (_inspectedPlayerId.HasValue && _manager.Phase == PvPGamePhase.COMBAT)
            {
                var inspOutcome = _manager.GetCombatOutcomeForPlayer(_inspectedPlayerId.Value);
                viewedCombatDone = inspOutcome.HasValue;
            }
            else
            {
                viewedCombatDone = myCombatDone;
            }

            bool isPaused = _manager.Phase != PvPGamePhase.COMBAT;
            int simFrame = engine?.FrameNumber ?? 0;

            // Create SkiaSharp surface
            var info = new SkiaSharp.SKImageInfo(w, h, SkiaSharp.SKColorType.Bgra8888, SkiaSharp.SKAlphaType.Premul);
            using var surface = SkiaSharp.SKSurface.Create(info);
            var canvas = surface.Canvas;
            canvas.Clear(new SkiaSharp.SKColor(30, 30, 30));

            viz.Draw(canvas, w, h, viewedCombatDone ? null : engine, simFrame, simProgress,
                viewedCombatDone || isPaused,
                _lastMouseX, _lastMouseY, _shopSpecs, _myPlayer.Gold,
                _orchestrator.EngineFps,
                player: _myPlayer,
                gameParams: _manager.Params,
                playerList: BuildPlayerList(),
                inspectedPlayerId: _inspectedPlayerId,
                viewedPlayer: _inspectedPlayerId.HasValue ? _manager.GetPlayer(_inspectedPlayerId.Value) : _myPlayer);

            // Draw "Waiting" overlay when our combat is done but phase is still COMBAT
            if (myCombatDone)
            {
                string waitMsg = "Waiting for other combats to finish...";
                int fontSize = Math.Max(16, w / 40);
                using var bgPaint = new SKPaint { Style = SKPaintStyle.Fill, Color = new SKColor(0, 0, 0, 140) };
                using var textPaint = new SKPaint { Color = new SKColor(240, 240, 240), TextSize = fontSize, IsAntialias = true };
                var textBounds = new SKRect();
                textPaint.MeasureText(waitMsg, ref textBounds);
                int pad = 12;
                float bx = w / 2f - textBounds.Width / 2f - pad;
                float by = h * 0.15f;
                canvas.DrawRoundRect(new SKRect(bx, by, bx + textBounds.Width + pad * 2, by + textBounds.Height + pad * 2), 8, 8, bgPaint);
                using var centeredPaint = new SKPaint { Color = new SKColor(240, 240, 240), TextSize = fontSize, IsAntialias = true, TextAlign = SKTextAlign.Center };
                canvas.DrawText(waitMsg, w / 2f, by + pad + textBounds.Height, centeredPaint);
            }

            // Copy pixels to WriteableBitmap for Avalonia display
            var skInfo = new SkiaSharp.SKImageInfo(w, h, SkiaSharp.SKColorType.Bgra8888, SkiaSharp.SKAlphaType.Premul);
            int length = skInfo.RowBytes * skInfo.Height;
            IntPtr temp = Marshal.AllocHGlobal(length);
            try
            {
                surface.ReadPixels(skInfo, temp, skInfo.RowBytes, 0, 0);
                var buffer = new byte[length];
                Marshal.Copy(temp, buffer, 0, length);

                var wb = new WriteableBitmap(
                    new PixelSize(w, h), new Vector(96, 96),
                    PixelFormat.Bgra8888, AlphaFormat.Premul);
                using (var fb = wb.Lock())
                {
                    Marshal.Copy(buffer, 0, fb.Address, length);
                }

                _image.Source = wb;
            }
            finally
            {
                Marshal.FreeHGlobal(temp);
            }
        }
    }
}
