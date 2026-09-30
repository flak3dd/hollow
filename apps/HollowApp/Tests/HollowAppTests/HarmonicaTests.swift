//
//  HarmonicaTests.swift
//  HollowAppTests
//
//  Unit tests verifying Harmonica physics (spring oscillator and projectile motion)
//  matching Charmbracelet's test suite and Ryan Juckett's harmonic oscillator equations.
//

import Foundation
import Testing
@testable import HollowApp

@Suite("Harmonica Physics")
struct HarmonicaTests {
    private let equalityThreshold = 1e-2

    private func isApproxEqual(_ a: Double, _ b: Double) -> Bool {
        abs(a - b) <= equalityThreshold
    }

    // MARK: - Projectile Tests (matching projectile_test.go)

    @Test("projectile initialization and single step")
    func testProjectileNew() {
        let x = 8.0
        let y = 20.0
        let z = 0.0

        var projectile = Harmonica.Projectile(
            deltaTime: Harmonica.fps(60),
            initialPosition: Harmonica.Point(x, y, z),
            initialVelocity: Harmonica.Vector(1, 1, 0),
            initialAcceleration: Harmonica.Vector(0, 9.81, 0)
        )

        let pos = projectile.update()
        #expect(Int(pos.x) == Int(x))
        #expect(Int(pos.y) == Int(y))
    }

    @Test("projectile linear motion without gravity")
    func testProjectileUpdate() {
        let fps = 60
        var projectile = Harmonica.Projectile(
            deltaTime: Harmonica.fps(fps),
            initialPosition: Harmonica.Point(0, 0, 0),
            initialVelocity: Harmonica.Vector(5, 5, 0),
            initialAcceleration: Harmonica.Vector(0, 0, 0)
        )

        let expectedCoordinates: [Harmonica.Point] = [
            Harmonica.Point(5.0, 5.0, 0),
            Harmonica.Point(10.0, 10.0, 0),
            Harmonica.Point(15.0, 15.0, 0),
            Harmonica.Point(20.0, 20.0, 0),
            Harmonica.Point(25.0, 25.0, 0),
            Harmonica.Point(30.0, 30.0, 0),
            Harmonica.Point(35.0, 35.0, 0),
        ]

        for expected in expectedCoordinates {
            var pos = Harmonica.Point.zero
            for _ in 0..<fps {
                pos = projectile.update()
            }

            let pvel = projectile.velocity
            #expect(isApproxEqual(pvel.x, 5.0))
            #expect(isApproxEqual(pvel.y, 5.0))
            #expect(isApproxEqual(pvel.z, 0.0))

            #expect(isApproxEqual(pos.x, expected.x))
            #expect(isApproxEqual(pos.y, expected.y))
        }
    }

    @Test("projectile motion under terminal gravity")
    func testProjectileUpdateGravity() {
        let fps = 60
        var projectile = Harmonica.Projectile(
            deltaTime: Harmonica.fps(fps),
            initialPosition: Harmonica.Point(0, 0, 0),
            initialVelocity: Harmonica.Vector(5, 5, 0),
            initialAcceleration: Harmonica.Vector.terminalGravity
        )

        let expectedCoordinates: [Harmonica.Point] = [
            Harmonica.Point(5.0, 9.82, 0),
            Harmonica.Point(10.0, 29.46, 0),
            Harmonica.Point(15.0, 58.90, 0),
            Harmonica.Point(20.0, 98.15, 0),
            Harmonica.Point(25.0, 147.22, 0),
            Harmonica.Point(30.0, 206.09, 0),
            Harmonica.Point(35.0, 274.77, 0),
        ]

        for expected in expectedCoordinates {
            var pos = Harmonica.Point.zero
            for _ in 0..<fps {
                pos = projectile.update()
            }

            let yacc = projectile.acceleration.y
            #expect(isApproxEqual(yacc, Harmonica.Vector.terminalGravity.y))

            #expect(isApproxEqual(pos.x, expected.x))
            #expect(isApproxEqual(pos.y, expected.y))
        }
    }

    // MARK: - Spring Tests

    @Test("zero angular frequency produces identity spring")
    func testZeroFrequencySpring() {
        let spring = Harmonica.Spring(fps: 60, frequency: 0.0, damping: 0.5)
        let (pos, vel) = spring.update(pos: 10.0, vel: 2.0, equilibrium: 100.0)
        #expect(pos == 10.0)
        #expect(vel == 2.0)
    }

    @Test("critically damped spring reaches equilibrium without overshooting")
    func testCriticallyDampedSpring() {
        let spring = Harmonica.Spring.critical
        #expect(spring.dampingType == .criticallyDamped)

        var pos = 0.0
        var vel = 0.0
        let target = 100.0

        var hasOvershot = false
        for _ in 0..<(60 * 3) {
            let next = spring.update(pos: pos, vel: vel, equilibrium: target)
            pos = next.pos
            vel = next.vel
            if pos > target + 0.001 {
                hasOvershot = true
            }
        }

        // Critically damped must never overshoot
        #expect(!hasOvershot)
        // Must converge close to target within 3 seconds
        #expect(abs(pos - target) < 0.01)
        #expect(abs(vel) < 0.01)
    }

    @Test("under-damped spring overshoots target before settling")
    func testUnderDampedSpringOvershoot() {
        let spring = Harmonica.Spring.bouncy
        #expect(spring.dampingType == .underDamped)

        var pos = 0.0
        var vel = 0.0
        let target = 100.0

        var didOvershoot = false
        for _ in 0..<(60 * 5) {
            let next = spring.update(pos: pos, vel: vel, equilibrium: target)
            pos = next.pos
            vel = next.vel
            if pos > target + 0.01 {
                didOvershoot = true
            }
        }

        #expect(didOvershoot)
        #expect(abs(pos - target) < 0.05)
    }

    @Test("over-damped spring converges monotonically without overshoot")
    func testOverDampedSpring() {
        let spring = Harmonica.Spring(fps: 60, frequency: 6.0, damping: 2.0)
        #expect(spring.dampingType == .overDamped)

        var pos = 0.0
        var vel = 0.0
        let target = 100.0

        var didOvershoot = false
        for _ in 0..<(60 * 6) {
            let next = spring.update(pos: pos, vel: vel, equilibrium: target)
            pos = next.pos
            vel = next.vel
            if pos > target + 0.001 {
                didOvershoot = true
            }
        }

        #expect(!didOvershoot)
        #expect(abs(pos - target) < 0.05)
    }

    @Test("presets are properly calibrated")
    func testPresets() {
        #expect(Harmonica.Spring.snappy.angularFrequency == 8.0)
        #expect(Harmonica.Spring.bouncy.dampingRatio < 1.0)
        #expect(Harmonica.Spring.critical.dampingRatio == 1.0)
    }
}
